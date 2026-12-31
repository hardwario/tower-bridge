//! Sensors behind the Bridge Module's I2C switch: the TOWER Climate Module
//! and the TOWER sensor tags, on either switch channel.
//!
//! Parts and addresses (see twr-sdk):
//! - SHT30 @0x45 (Climate Module R2) or 0x44 (Humidity Tag R4): temperature
//!   and humidity
//! - SHT20 @0x40: humidity, and temperature except on a Climate Module R1
//!   (Climate Module R1, Humidity Tag)
//! - HDC2080 @0x40 or 0x41: temperature and humidity (Humidity Tag R2)
//! - HTS221 @0x5F: temperature and humidity (Humidity Tag R1)
//! - TMP112 @0x48: temperature (Climate Module R1, Temperature Tag; the tag
//!   can also sit at 0x49)
//! - OPT3001 @0x44: illuminance (Climate Module, Lux Meter Tag; the tag can
//!   also sit at 0x45)
//! - MPL3115A2 @0x60: pressure (Climate Module, Barometer Tag)
//! - LP8 behind an SC16IS740 @0x4D: CO2 (CO2 Module, see [`crate::co2`])
//! - SGPC3 @0x58: TVOC (VOC-LP Tag)
//! - SGP30 @0x58: TVOC and eCO2 (VOC Tag)
//!
//! Every channel is probed part by part, at the default address first. A
//! Climate Module is recognised by its parts at their default addresses (an
//! SHT30, or an SHT20 with a TMP112); any other part is named after the tag
//! that carries it. Every part found is measured. When two parts on a channel
//! measure the same quantity, the first one found gives the channel's value
//! (by [`SensorKind`] order among parts found together) and keeps giving it
//! while it is present; the other is a further sensor with its own series
//! (`sht20-40`).
//!
//! A measurement cycle triggers every conversion on a channel first and then
//! collects the results as they become ready, so one channel takes about one
//! second (the OPT3001 800 ms conversion dominates). Channels are measured
//! one after the other, because the same addresses are used on both.
//!
//! CO2 and TVOC keep their own pace: the LP8 is measured at the end of its
//! channel's cycle once 16 s have passed since the last time, the SGPC3
//! every 30 s and the SGP30 every second, between the cycles
//! ([`Sensors::service`]) and while their channel's cycle waits; a cycle
//! reports their latest values.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::bus::{BusError, Clock, I2cBus};
use crate::co2::{self, Co2Module};
use crate::model::{Metric, ModuleKind, SensorSource, Values};
use crate::sensors::sgp::{self, Sgp};
use crate::sensors::{SensorError, hdc2080, hts221, mpl3115a2, opt3001, sht20, sht30, tmp112};

/// A CO2 value is reported for this long after its measurement (the LP8
/// measures at most every 16 s).
const CO2_MAX_AGE: Duration = Duration::from_secs(60);
/// The SGPC3 measures every 30 s.
const VOC_MAX_AGE: Duration = Duration::from_secs(90);

/// I2C switch on the Bridge Module (one bit per downstream channel).
pub const SWITCH_ADDR: u8 = 0x70;

/// Which switch channels to look for sensors on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelMode {
    /// Both channels.
    #[default]
    Auto,
    Channel0,
    Channel1,
}

impl ChannelMode {
    pub fn channels(self) -> &'static [u8] {
        match self {
            ChannelMode::Auto => &[0, 1],
            ChannelMode::Channel0 => &[0],
            ChannelMode::Channel1 => &[1],
        }
    }
}

/// The order decides which part gives a channel's value when two measure the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorKind {
    Sht30,
    Tmp112,
    Sht20,
    Hdc2080,
    Hts221,
    Opt3001,
    Mpl3115a2,
}

impl SensorKind {
    pub fn name(self) -> &'static str {
        match self {
            SensorKind::Sht30 => "SHT30",
            SensorKind::Sht20 => "SHT20",
            SensorKind::Hdc2080 => "HDC2080",
            SensorKind::Hts221 => "HTS221",
            SensorKind::Tmp112 => "TMP112",
            SensorKind::Opt3001 => "OPT3001",
            SensorKind::Mpl3115a2 => "MPL3115A2",
        }
    }

    fn metrics(self) -> &'static [Metric] {
        match self {
            SensorKind::Sht30 | SensorKind::Sht20 | SensorKind::Hdc2080 | SensorKind::Hts221 => {
                &[Metric::Temperature, Metric::Humidity]
            }
            SensorKind::Tmp112 => &[Metric::Temperature],
            SensorKind::Opt3001 => &[Metric::Illuminance],
            SensorKind::Mpl3115a2 => &[Metric::Pressure],
        }
    }

    /// The address on a Climate Module (and a tag's default).
    pub fn default_address(self) -> u8 {
        match self {
            SensorKind::Sht30 => sht30::ADDR,
            SensorKind::Sht20 => sht20::ADDR,
            SensorKind::Hdc2080 => hdc2080::ADDR,
            SensorKind::Hts221 => hts221::ADDR,
            SensorKind::Tmp112 => tmp112::ADDR,
            SensorKind::Opt3001 => opt3001::ADDR,
            SensorKind::Mpl3115a2 => mpl3115a2::ADDR,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Absent,
    Uninit,
    Ready,
}

const LOW_BITS_RECENT: usize = 32;
const LOW_BITS_VARIETY: usize = 12;
const LOW_BITS_STEP: u8 = 3;
const LOW_BITS_SUSPECT: u8 = 72;
const LOW_BITS_CLEAR: u8 = 48;
const LOW_BITS_MAX: u8 = 80;

#[derive(Clone, Copy, Debug, Default)]
struct LowBits {
    recent: [u32; LOW_BITS_RECENT],
    len: usize,
    next: usize,
    score: u8,
    suspect: bool,
}

impl LowBits {
    fn push(&mut self, raw: u32) -> bool {
        let last = (self.next + LOW_BITS_RECENT - 1) % LOW_BITS_RECENT;
        if self.len > 0 && self.recent[last] == raw {
            return self.suspect;
        }
        self.recent[self.next] = raw;
        self.next = (self.next + 1) % LOW_BITS_RECENT;
        self.len = (self.len + 1).min(LOW_BITS_RECENT);
        let varied = self.len == LOW_BITS_RECENT && {
            let mut sorted = self.recent;
            sorted.sort_unstable();
            1 + sorted.windows(2).filter(|w| w[0] != w[1]).count() >= LOW_BITS_VARIETY
        };
        self.score = if varied && raw & 0b111 == 0 {
            self.score.saturating_add(LOW_BITS_STEP).min(LOW_BITS_MAX)
        } else {
            self.score.saturating_sub(1)
        };
        if self.score >= LOW_BITS_SUSPECT {
            self.suspect = true;
        } else if self.score <= LOW_BITS_CLEAR {
            self.suspect = false;
        }
        self.suspect
    }
}

const BURST_EVERY: Duration = Duration::from_secs(600);
const OPT3001_BURST: u16 = 30;
const MPL3115A2_BURST: u16 = 300;
const OPT3001_QUIET_PAIR: u8 = 3;

// With both limits between two result codes a lone OPT3001 always sets a flag, two ANDed none.
#[derive(Clone, Copy, Debug, Default)]
struct Burst {
    next: Duration,
    left: u16,
    exponent: u8,
    // In half codes of the range below `exponent`, so never equal to a result.
    limit: u16,
    step: i16,
    quiet: u8,
    // High and low flag seen in this burst.
    crossed: (bool, bool),
    suspect: bool,
}

impl Burst {
    fn later(self, now: Duration) -> Burst {
        Burst {
            next: now + BURST_EVERY,
            suspect: self.suspect,
            ..Burst::default()
        }
    }

    fn step(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        kind: SensorKind,
        addr: u8,
    ) -> Result<Option<u32>, SensorError> {
        let opt = kind == SensorKind::Opt3001;
        let mut raw = None;
        if self.left == 0 {
            self.left = if opt { OPT3001_BURST } else { MPL3115A2_BURST };
            self.quiet = 0;
            self.crossed = (false, false);
            if opt {
                let v = opt3001::fetch_raw(bus, addr)?;
                let hundredths = u32::from(v & 0x0FFF) << (v >> 12);
                let Some(exponent) = (1..=11u8).find(|&e| hundredths >> e < 2048) else {
                    *self = self.later(clock.now());
                    return Ok(None);
                };
                self.exponent = exponent;
                self.limit = (2 * (hundredths >> exponent) + 1) as u16;
                self.step = 0;
            }
        } else {
            self.left -= 1;
            if opt {
                match opt3001::limit_flags(bus, addr, self.exponent)? {
                    Some((true, false)) => {
                        self.crossed.0 = true;
                        self.step = (self.step * 2).clamp(2, 2048);
                    }
                    Some((false, true)) => {
                        self.crossed.1 = true;
                        self.step = (self.step * 2).clamp(-2048, -2);
                    }
                    Some((false, false)) => {
                        self.quiet += 1;
                        self.step = 0;
                    }
                    _ => {}
                }
                self.limit = (i32::from(self.limit) + i32::from(self.step)).clamp(1, 4095) as u16;
            } else {
                raw = Some((mpl3115a2::fetch(bus)?.0 * 4.0).round() as u32);
            }
            if self.left == 0 {
                if opt {
                    if self.quiet >= OPT3001_QUIET_PAIR {
                        self.suspect = true;
                    } else if self.quiet == 0 && self.crossed == (true, true) {
                        self.suspect = false;
                    }
                    opt3001::set_limits(bus, addr, opt3001::NO_LIMITS.0, opt3001::NO_LIMITS.1)?;
                }
                *self = self.later(clock.now());
                return Ok(raw);
            }
        }
        if opt {
            let limit = u16::from(self.exponent - 1) << 12 | self.limit;
            opt3001::set_limits(bus, addr, limit, limit)?;
            opt3001::trigger_fast(bus, addr, self.exponent)?;
            self.next = clock.now() + opt3001::FAST_CONVERSION_TIME;
        } else {
            mpl3115a2::trigger_fast(bus)?;
            self.next = clock.now() + mpl3115a2::FAST_CONVERSION_TIME;
        }
        Ok(raw)
    }
}

/// One sensor part on a channel.
#[derive(Clone, Copy, Debug)]
struct Part {
    kind: SensorKind,
    slot: Slot,
    /// Failed measurements in a row.
    fails: u8,
    /// 7-bit I2C address it answered at.
    addr: u8,
    low_bits: LowBits,
    burst: Burst,
}

impl Part {
    fn present(self) -> bool {
        self.slot != Slot::Absent
    }

    fn ready(self) -> bool {
        self.slot == Slot::Ready
    }

    fn bursts(self) -> bool {
        self.ready() && matches!(self.kind, SensorKind::Opt3001 | SensorKind::Mpl3115a2)
    }

    fn suspect(self) -> bool {
        self.low_bits.suspect || self.burst.suspect
    }

    fn id(self) -> String {
        format!("{}-{:02x}", self.kind.name().to_lowercase(), self.addr)
    }

    fn found(kind: SensorKind, slot: Slot, addr: u8) -> Part {
        Part {
            kind,
            slot,
            fails: 0,
            addr,
            low_bits: LowBits::default(),
            burst: Burst::default(),
        }
    }
}

fn collision_ended(channel: u8, part: &Part) {
    info!(
        "I2C channel {channel}: {} at 0x{:02X} no longer looks garbled",
        part.kind.name(),
        part.addr
    );
}

/// A part that fails this many measurements in a row is taken as unplugged;
/// the periodic probe finds it again when it comes back.
const PART_GIVE_UP: u8 = 3;

/// Result of measuring one channel.
#[derive(Clone, Debug, Default)]
pub struct CycleReport {
    pub values: Values,
    pub errors: Vec<(SensorKind, SensorError)>,
    pub duration: Duration,
    /// The switch did not select the channel, or lost it during the cycle:
    /// nothing could be measured. A failed cycle, unlike one that simply
    /// has no value yet (a CO2 Module charging).
    pub unreachable: bool,
    pub further: Vec<(String, Values)>,
}

/// Offsets from the trigger point at which results are collected.
const FAST_FETCH_AT: Duration = Duration::from_millis(100);
const READY_POLL: Duration = Duration::from_millis(50);
const READY_POLL_COUNT: usize = 6;
const SHT20_RETRY: Duration = Duration::from_millis(20);

pub fn select_channel(bus: &mut dyn I2cBus, channel: u8) -> Result<(), BusError> {
    bus.write(SWITCH_ADDR, &[1u8 << channel])
}

/// `Ok(Some(_))` when the part answered, `Ok(None)` when it did not;
/// transport failures propagate.
fn answered<T>(r: Result<T, BusError>) -> Result<Option<T>, BusError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_fatal() => Err(e),
        Err(_) => Ok(None),
    }
}

/// The parts found on one switch channel.
#[derive(Clone, Debug)]
pub struct ChannelSensors {
    channel: u8,
    // Parts that gave up are removed after the cycle, so indexes stay valid during it.
    parts: Vec<Part>,
    /// The part giving the channel's value of each metric, by kind and
    /// address; see [`primary_part`](Self::primary_part).
    primary: Vec<(Metric, SensorKind, u8)>,
    /// Whether the channel was taken for a Climate Module R1: kept while its
    /// SHT20 and TMP112 are there, so a part that misses a probe does not
    /// turn the module into tags.
    r1: bool,
    co2: Option<Co2Module>,
    voc: Option<Sgp>,
    /// Modules kept from before a re-detection (Rescan, a channel change):
    /// taken over if found again, instead of starting them anew (a minute
    /// of charging for the LP8, a new preheat for the SGPC3 that loses what
    /// it learnt since its baseline was stored).
    spare_co2: Option<Co2Module>,
    spare_voc: Option<Sgp>,
    /// Where the LP8 and SGPC3 keep their state between runs.
    state_dir: Option<PathBuf>,
}

impl ChannelSensors {
    fn new(channel: u8, state_dir: Option<PathBuf>) -> Self {
        Self {
            channel,
            parts: Vec::new(),
            primary: Vec::new(),
            r1: false,
            co2: None,
            voc: None,
            spare_co2: None,
            spare_voc: None,
            state_dir,
        }
    }

    fn state_file(&self, name: &str) -> Option<PathBuf> {
        self.state_dir
            .as_ref()
            .map(|d| d.join(format!("{name}-channel{}.txt", self.channel)))
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.co2.is_none() && self.voc.is_none()
    }

    fn find(&self, kind: SensorKind) -> Option<&Part> {
        self.parts.iter().find(|p| p.kind == kind)
    }

    fn has(&self, kind: SensorKind, addr: u8) -> bool {
        self.parts.iter().any(|p| p.kind == kind && p.addr == addr)
    }

    fn add(&mut self, part: Part) {
        self.parts.push(part);
        self.parts.sort_by_key(|p| (p.kind, p.addr));
    }

    /// Look for the parts not present yet (the channel must be selected).
    /// Returns whether one was found.
    fn probe(&mut self, bus: &mut dyn I2cBus, clock: &dyn Clock) -> Result<bool, BusError> {
        let mut found = false;
        // The light sensor first, by its ID: at 0x45 an OPT3001 would also
        // acknowledge the SHT30 soft reset below. 0x45 is not probed while an
        // SHT30 holds it.
        for addr in [opt3001::ADDR, opt3001::ALT_ADDR] {
            if self.has(SensorKind::Opt3001, addr) || self.has(SensorKind::Sht30, addr) {
                continue;
            }
            if answered(opt3001::device_id(bus, addr))? == Some(opt3001::DEVICE_ID) {
                self.add(Part::found(SensorKind::Opt3001, Slot::Uninit, addr));
                found = true;
            }
        }
        // SHT humidity sensors only acknowledge commands, so probe with a
        // soft reset (an idle SHT3x does not even acknowledge a read).
        for addr in [sht30::ADDR, sht30::TAG_ADDR] {
            if self.has(SensorKind::Sht30, addr) || self.has(SensorKind::Opt3001, addr) {
                continue;
            }
            if answered(sht30::soft_reset(bus, addr))?.is_none() {
                continue;
            }
            clock.sleep(sht30::RESET_TIME);
            // An OPT3001 at 0x44 whose ID read just failed acknowledges the
            // soft reset too; only an SHT30 passes a checksummed measurement.
            if addr == sht30::TAG_ADDR {
                let r = sht30::trigger(bus, addr)
                    .map_err(SensorError::from)
                    .and_then(|()| {
                        clock.sleep(sht30::MEASURE_TIME);
                        sht30::fetch(bus, addr)
                    });
                match r {
                    Err(SensorError::Bus(e)) if e.is_fatal() => return Err(e),
                    Err(_) => continue,
                    Ok(_) => {}
                }
            }
            self.add(Part::found(SensorKind::Sht30, Slot::Ready, addr));
            found = true;
        }
        for addr in [hdc2080::ADDR, hdc2080::ALT_ADDR] {
            if self.has(SensorKind::Hdc2080, addr) || self.has(SensorKind::Sht20, addr) {
                continue;
            }
            if crate::sensors::identify::is_hdc2080(bus, addr)? {
                self.add(Part::found(SensorKind::Hdc2080, Slot::Ready, addr));
                found = true;
            }
        }
        // An HDC2080 at 0x40 would accept the SHT20's soft reset too (and
        // read back nonsense, -46.85 °C from zeros), so the SHT20 is not
        // looked for there.
        if self.find(SensorKind::Sht20).is_none()
            && !self.has(SensorKind::Hdc2080, sht20::ADDR)
            && answered(sht20::soft_reset(bus))?.is_some()
        {
            clock.sleep(sht20::RESET_TIME);
            self.add(Part::found(SensorKind::Sht20, Slot::Ready, sht20::ADDR));
            found = true;
        }
        if self.find(SensorKind::Hts221).is_none()
            && answered(hts221::who_am_i(bus))? == Some(hts221::WHO_AM_I)
        {
            self.add(Part::found(SensorKind::Hts221, Slot::Uninit, hts221::ADDR));
            found = true;
        }
        for addr in [tmp112::ADDR, tmp112::ALT_ADDR] {
            if !self.has(SensorKind::Tmp112, addr) && answered(tmp112::probe(bus, addr))?.is_some()
            {
                self.add(Part::found(SensorKind::Tmp112, Slot::Ready, addr));
                found = true;
            }
        }
        if self.find(SensorKind::Mpl3115a2).is_none()
            && answered(mpl3115a2::who_am_i(bus))? == Some(mpl3115a2::WHO_AM_I)
        {
            self.add(Part::found(
                SensorKind::Mpl3115a2,
                Slot::Uninit,
                mpl3115a2::ADDR,
            ));
            found = true;
        }
        if self.voc.is_none()
            && let Some(chip) = sgp::probe(bus)?
        {
            self.voc = match self.spare_voc.take().filter(|v| v.chip() == chip) {
                Some(voc) => Some(voc),
                None => {
                    let store = self.state_file(chip.spec().prefix);
                    answered(Sgp::start(bus, clock, chip, self.channel, store))?
                }
            };
            found |= self.voc.is_some();
        }
        if self.co2.is_none() && Co2Module::probe(bus)? {
            self.co2 = match self.spare_co2.take() {
                Some(co2) => Some(co2),
                None => {
                    let store = self.state_file("lp8");
                    answered(Co2Module::start(bus, clock, self.channel, store))?
                }
            };
            found |= self.co2.is_some();
        }
        self.r1 = self.climate_module() == Some(ModuleKind::ClimateModuleR1);
        self.settle_primary();
        Ok(found)
    }

    /// Whether `kind` is present at its Climate Module address.
    fn at_default(&self, kind: SensorKind) -> bool {
        self.find(kind)
            .is_some_and(|p| p.addr == kind.default_address())
    }

    /// The Climate Module whose parts are on this channel, if any.
    fn climate_module(&self) -> Option<ModuleKind> {
        let lux_or_baro =
            self.at_default(SensorKind::Opt3001) || self.find(SensorKind::Mpl3115a2).is_some();
        if self.at_default(SensorKind::Sht30) && lux_or_baro {
            Some(ModuleKind::ClimateModuleR2)
        } else if self.at_default(SensorKind::Sht20)
            && self.at_default(SensorKind::Tmp112)
            && (self.r1
                || (self.at_default(SensorKind::Opt3001) && self.at_default(SensorKind::Mpl3115a2)))
        {
            // Only all four parts make an R1: a Humidity Tag and a
            // Temperature Tag together have the same SHT20 and TMP112.
            // Once found, it stays one while the SHT20 and TMP112 are there.
            Some(ModuleKind::ClimateModuleR1)
        } else {
            None
        }
    }

    fn module_of(&self, i: usize) -> ModuleKind {
        let part = self.parts[i];
        let tag = match part.kind {
            SensorKind::Sht30 | SensorKind::Sht20 | SensorKind::Hdc2080 | SensorKind::Hts221 => {
                ModuleKind::HumidityTag
            }
            SensorKind::Tmp112 => ModuleKind::TemperatureTag,
            SensorKind::Opt3001 => ModuleKind::LuxMeterTag,
            SensorKind::Mpl3115a2 => ModuleKind::BarometerTag,
        };
        // A part at a tag's alternative address, or an SHT20 or TMP112 next to an R2, is a tag.
        let module = self.climate_module();
        let own = match module {
            Some(ModuleKind::ClimateModuleR2) => matches!(
                part.kind,
                SensorKind::Sht30 | SensorKind::Opt3001 | SensorKind::Mpl3115a2
            ),
            Some(_) => matches!(
                part.kind,
                SensorKind::Sht20
                    | SensorKind::Tmp112
                    | SensorKind::Opt3001
                    | SensorKind::Mpl3115a2
            ),
            None => false,
        };
        match module {
            Some(module) if own && part.addr == part.kind.default_address() => module,
            _ => tag,
        }
    }

    // On a Climate Module R1 the TMP112 measures temperature, not the SHT20.
    fn measures(&self, i: usize, metric: Metric) -> bool {
        let kind = self.parts[i].kind;
        kind.metrics().contains(&metric)
            && !(kind == SensorKind::Sht20
                && metric == Metric::Temperature
                && self.module_of(i) == ModuleKind::ClimateModuleR1)
    }

    /// The part giving the channel's value of `metric`: the one recorded
    /// as primary while it is present, even when it misses a cycle or was
    /// dropped for a while, so the channel's series never switches to
    /// another sensor; none while it is away. A new part takes the role only
    /// when none was recorded, or the recorded one is there but no longer
    /// measures the metric (an SHT20 that became part of a Climate Module R1).
    fn primary_part(&self, metric: Metric, measuring: &[usize]) -> Option<usize> {
        match self.primary.iter().find(|(m, _, _)| *m == metric) {
            Some(&(_, kind, addr)) => match measuring
                .iter()
                .copied()
                .find(|&i| self.parts[i].kind == kind && self.parts[i].addr == addr)
            {
                Some(i) => Some(i),
                None if self.has(kind, addr) => measuring.first().copied(),
                None => None,
            },
            None => measuring.first().copied(),
        }
    }

    /// Every (metric, part, primary) this channel measures, by metric, the
    /// primary part of a metric first.
    fn metric_parts(&self) -> Vec<(Metric, usize, bool)> {
        let mut roles = Vec::new();
        for metric in [
            Metric::Temperature,
            Metric::Humidity,
            Metric::Illuminance,
            Metric::Pressure,
        ] {
            let measuring: Vec<usize> = (0..self.parts.len())
                .filter(|&i| self.measures(i, metric))
                .collect();
            let primary = self.primary_part(metric, &measuring);
            roles.extend(primary.map(|i| (metric, i, true)));
            roles.extend(
                measuring
                    .into_iter()
                    .filter(|&i| Some(i) != primary)
                    .map(|i| (metric, i, false)),
            );
        }
        roles
    }

    /// Record the primary part of every metric (after parts were found).
    fn settle_primary(&mut self) {
        for (metric, i, primary) in self.metric_parts() {
            if !primary {
                continue;
            }
            let Part { kind, addr, .. } = self.parts[i];
            self.primary.retain(|(m, _, _)| *m != metric);
            self.primary.push((metric, kind, addr));
        }
    }

    pub fn sources(&self) -> Vec<SensorSource> {
        let roles = self.metric_parts();
        roles
            .iter()
            .map(|&(metric, i, primary)| {
                let part = self.parts[i];
                let further = !primary;
                SensorSource {
                    metric,
                    channel: self.channel,
                    module: self.module_of(i),
                    sensor: part.kind.name().into(),
                    address: part.addr,
                    sensor_id: further.then(|| part.id()),
                    address_collision: part.suspect(),
                }
            })
            .chain(self.co2.is_some().then(|| SensorSource {
                metric: Metric::Co2,
                channel: self.channel,
                module: ModuleKind::Co2Module,
                sensor: "LP8".into(),
                address: co2::UART,
                sensor_id: None,
                address_collision: false,
            }))
            .chain(self.voc.iter().flat_map(|v| {
                let spec = v.chip().spec();
                spec.metrics.iter().map(move |&metric| SensorSource {
                    metric,
                    channel: self.channel,
                    module: spec.module,
                    sensor: spec.name.into(),
                    address: sgp::ADDR,
                    sensor_id: None,
                    address_collision: false,
                })
            }))
            .collect()
    }

    /// Measure TVOC and run burst steps when due (the channel must be
    /// selected); `climate` is this channel's temperature and humidity, for
    /// compensation.
    fn service(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        climate: Option<(f64, f64)>,
    ) -> Result<(), BusError> {
        self.service_voc(bus, clock, climate)?;
        for i in 0..self.parts.len() {
            let part = self.parts[i];
            if !part.bursts() || part.burst.next > clock.now() {
                continue;
            }
            let was = part.suspect();
            let mut burst = part.burst;
            match burst.step(bus, clock, part.kind, part.addr) {
                Ok(raw) => {
                    self.parts[i].burst = burst;
                    if let Some(raw) = raw {
                        self.parts[i].low_bits.push(raw);
                    }
                }
                Err(SensorError::Bus(e)) if e.is_fatal() => return Err(e),
                Err(e) => {
                    debug!(
                        "{} on channel {}: burst failed: {e}",
                        part.kind.name(),
                        self.channel
                    );
                    self.parts[i].burst = burst.later(clock.now());
                }
            }
            self.note_collision(i, was);
        }
        Ok(())
    }

    fn service_voc(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        climate: Option<(f64, f64)>,
    ) -> Result<(), BusError> {
        if let Some(voc) = self.voc.as_mut() {
            voc.service(bus, clock, climate)?;
            if voc.gone() {
                let module = voc.chip().spec().module.name();
                info!("{module} on channel {} stopped answering", self.channel);
                self.voc = None;
            }
        }
        Ok(())
    }

    fn next_service(&self) -> Option<Duration> {
        let bursts = self
            .parts
            .iter()
            .filter(|p| p.bursts())
            .map(|p| p.burst.next);
        self.voc
            .as_ref()
            .map(Sgp::next)
            .into_iter()
            .chain(bursts)
            .min()
    }

    /// The jobs due could not be served.
    fn missed(&mut self, now: Duration) {
        for part in self
            .parts
            .iter_mut()
            .filter(|p| p.bursts() && p.burst.next <= now)
        {
            part.burst = part.burst.later(now);
        }
        if let Some(voc) = self.voc.as_mut().filter(|v| v.due(now)) {
            voc.missed(now);
            if voc.gone() {
                let module = voc.chip().spec().module.name();
                info!("{module} on channel {} stopped answering", self.channel);
                self.voc = None;
            }
        }
    }

    /// A measurement of part `i` succeeded: its failures in a row start over.
    fn measured(&mut self, i: usize) {
        self.parts[i].fails = 0;
    }

    fn watch_low_bits(&mut self, i: usize, raw: u32) {
        let was = self.parts[i].suspect();
        self.parts[i].low_bits.push(raw);
        self.note_collision(i, was);
    }

    fn note_collision(&mut self, i: usize, was: bool) {
        let channel = self.channel;
        let part = &self.parts[i];
        if part.suspect() == was {
            return;
        }
        if was {
            collision_ended(channel, part);
        } else {
            warn!(
                "I2C channel {channel}: {} at 0x{:02X} gives garbled data; another device answers at its address (move the tag to the other channel)",
                part.kind.name(),
                part.addr
            );
        }
    }

    fn end_collisions(&self) {
        for part in self.parts.iter().filter(|p| p.suspect()) {
            collision_ended(self.channel, part);
        }
    }

    /// Sort out a part's result: failures are recorded and the part is set
    /// up again next time, or given up after [`PART_GIVE_UP`] failed
    /// measurements in a row (a set-up that works does not reset the count;
    /// see [`measured`](Self::measured)). `Err` only for transport failures.
    fn check<T>(
        &mut self,
        errors: &mut Vec<(SensorKind, SensorError)>,
        i: usize,
        r: Result<T, SensorError>,
    ) -> Result<Option<T>, BusError> {
        let channel = self.channel;
        let part = &mut self.parts[i];
        let kind = part.kind;
        match r {
            Ok(v) => Ok(Some(v)),
            Err(SensorError::Bus(e)) if e.is_fatal() => Err(e),
            Err(e) => {
                debug!("{} on channel {channel} failed: {e}", kind.name());
                part.fails = part.fails.saturating_add(1);
                if part.fails >= PART_GIVE_UP {
                    info!("{} on channel {channel} stopped answering", kind.name());
                    if part.suspect() {
                        collision_ended(channel, part);
                    }
                    part.slot = Slot::Absent;
                } else {
                    part.slot = Slot::Uninit;
                }
                errors.push((kind, e));
                Ok(None)
            }
        }
    }

    /// Measure this channel; see [`Sensors::measure_with`]. `pressure_hint`
    /// is the ambient pressure measured elsewhere, for the CO2 compensation;
    /// `climate` is this channel's last temperature and humidity, for TVOC.
    ///
    /// The SGP is taken out for the cycle, so the idle hook can service it;
    /// it is put back on every return, an early `?` included, so a bus error
    /// does not drop its state (preheat, baseline timer) and re-initialise it.
    fn measure_with(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        idle: &mut dyn FnMut(&mut dyn I2cBus, Duration) -> bool,
        pressure_hint: Option<f64>,
        climate: Option<(f64, f64)>,
    ) -> Result<CycleReport, BusError> {
        let mut voc = self.voc.take();
        let result = self.measure_channel(bus, clock, idle, pressure_hint, climate, &mut voc);
        if voc.is_some() {
            self.voc = voc;
        }
        result
    }

    /// The body of [`ChannelSensors::measure_with`], with the SGP lent out.
    fn measure_channel(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        idle: &mut dyn FnMut(&mut dyn I2cBus, Duration) -> bool,
        pressure_hint: Option<f64>,
        climate: Option<(f64, f64)>,
        voc: &mut Option<Sgp>,
    ) -> Result<CycleReport, BusError> {
        let started = clock.now();
        let mut report = CycleReport::default();
        let channel = self.channel;
        match select_channel(bus, channel) {
            Ok(()) => {}
            Err(e) if e.is_fatal() => return Err(e),
            Err(e) => {
                debug!("I2C switch did not accept channel {channel}: {e}");
                report.duration = clock.now() - started;
                report.unreachable = true;
                return Ok(report);
            }
        }
        let errors = &mut report.errors;
        let roles = self.metric_parts();
        let temperature_of = |i: usize| {
            roles
                .iter()
                .any(|&(m, p, _)| m == Metric::Temperature && p == i)
        };

        // Long waits go to the idle hook, which may use the bus meanwhile (a
        // relay on the other channel); then this channel is selected again.
        // Returns false when that failed: reading now would reach the other
        // channel's sensors at the same addresses.
        // The SGP30 wants a reading every second, also while this waits.
        let voc = &mut *voc;
        let mut idle_until = |bus: &mut dyn I2cBus, until: Duration| -> Result<bool, BusError> {
            loop {
                let next = voc.as_ref().map(Sgp::next).filter(|n| *n < until);
                if idle(bus, next.unwrap_or(until)) {
                    match select_channel(bus, channel) {
                        Ok(()) => {}
                        Err(e) if e.is_fatal() => return Err(e),
                        Err(e) => {
                            debug!("cannot select I2C channel {channel} again: {e}");
                            return Ok(false);
                        }
                    }
                }
                match (next, voc.as_mut()) {
                    (Some(_), Some(v)) => {
                        v.service(bus, clock, climate)?;
                    }
                    _ => return Ok(true),
                }
            }
        };
        let mut on_channel = true;

        // Set up parts that are new or failed last time.
        for i in 0..self.parts.len() {
            let Part {
                kind, slot, addr, ..
            } = self.parts[i];
            if slot != Slot::Uninit {
                continue;
            }
            let r = match kind {
                SensorKind::Sht30 => sht30::soft_reset(bus, addr).map(|()| sht30::RESET_TIME),
                SensorKind::Sht20 => sht20::soft_reset(bus).map(|()| sht20::RESET_TIME),
                SensorKind::Hts221 => hts221::power_on(bus).map(|()| hts221::BOOT_TIME),
                SensorKind::Tmp112 | SensorKind::Hdc2080 => Ok(Duration::ZERO),
                SensorKind::Opt3001 => opt3001::init(bus, addr).map(|()| Duration::ZERO),
                SensorKind::Mpl3115a2 => {
                    mpl3115a2::reset(bus);
                    // A second of reset: keep the relay responsive meanwhile.
                    on_channel = idle_until(bus, clock.now() + mpl3115a2::RESET_TIME)?;
                    if !on_channel {
                        break;
                    }
                    mpl3115a2::configure(bus).map(|()| Duration::ZERO)
                }
            };
            if let Some(wait) = self.check(errors, i, r.map_err(SensorError::from))? {
                clock.sleep(wait);
                self.parts[i].slot = Slot::Ready;
            }
        }
        if !on_channel {
            self.parts.retain(|p| p.present());
            self.voc = voc.take();
            report.duration = clock.now() - started;
            report.unreachable = true;
            return Ok(report);
        }

        // Trigger all conversions. The SHT20 measures one quantity at a time:
        // temperature first (when it measures it), then humidity.
        let t0 = clock.now();
        for i in 0..self.parts.len() {
            let Part { kind, addr, .. } = self.parts[i];
            if !self.parts[i].ready() {
                continue;
            }
            let r = match kind {
                SensorKind::Sht30 => sht30::trigger(bus, addr),
                SensorKind::Hdc2080 => hdc2080::trigger(bus, addr),
                SensorKind::Hts221 => hts221::trigger(bus),
                SensorKind::Tmp112 => tmp112::trigger(bus, addr),
                SensorKind::Sht20 if temperature_of(i) => sht20::trigger_temperature(bus),
                SensorKind::Sht20 => sht20::trigger_humidity(bus),
                SensorKind::Opt3001 => opt3001::trigger(bus, addr),
                SensorKind::Mpl3115a2 => mpl3115a2::trigger(bus),
            };
            self.check(errors, i, r.map_err(SensorError::from))?;
        }

        let mut measured = vec![Values::default(); self.parts.len()];

        // Fast sensors.
        clock.sleep_until(t0 + FAST_FETCH_AT);
        for i in 0..self.parts.len() {
            let Part { kind, addr, .. } = self.parts[i];
            if !self.parts[i].ready() {
                continue;
            }
            match kind {
                SensorKind::Sht30 | SensorKind::Hdc2080 | SensorKind::Hts221 => {
                    let r = match kind {
                        SensorKind::Sht30 => sht30::fetch(bus, addr),
                        SensorKind::Hdc2080 => hdc2080::fetch(bus, addr),
                        _ => poll_ready(
                            clock,
                            || hts221::is_ready(bus),
                            READY_POLL_COUNT,
                            READY_POLL,
                        )
                        .and_then(|()| hts221::fetch(bus)),
                    };
                    if let Some((t, rh)) = self.check(errors, i, r)? {
                        self.measured(i);
                        measured[i].temperature = Some(t);
                        measured[i].humidity = Some(rh.clamp(0.0, 100.0));
                    }
                }
                SensorKind::Tmp112 => {
                    let r = poll_ready(clock, || tmp112::is_ready(bus, addr), 3, SHT20_RETRY)
                        .and_then(|()| tmp112::fetch(bus, addr));
                    if let Some(t) = self.check(errors, i, r)? {
                        self.measured(i);
                        measured[i].temperature = Some(t);
                        // The 12-bit register: steps of 0.0625 °C.
                        self.watch_low_bits(i, ((t / 0.0625).round() as i32 & 0x0FFF) as u32);
                    }
                }
                SensorKind::Sht20 => {
                    if temperature_of(i) {
                        let r = sht20_fetch(clock, || sht20::fetch_temperature(bus));
                        if let Some(t) = self.check(errors, i, r)? {
                            self.measured(i);
                            measured[i].temperature = Some(t);
                        }
                        if !self.parts[i].ready() {
                            continue;
                        }
                        let r = sht20::trigger_humidity(bus).map_err(SensorError::from);
                        if self.check(errors, i, r)?.is_none() {
                            continue;
                        }
                        clock.sleep(sht20::HUMIDITY_TIME);
                    }
                    let r = sht20_fetch(clock, || sht20::fetch_humidity(bus));
                    if let Some(rh) = self.check(errors, i, r)? {
                        self.measured(i);
                        measured[i].humidity = Some(rh.clamp(0.0, 100.0));
                    }
                }
                SensorKind::Opt3001 | SensorKind::Mpl3115a2 => {}
            }
        }

        // Slow sensors, the barometer first; waiting for them goes to the idle hook.
        for (kind, conversion) in [
            (SensorKind::Mpl3115a2, mpl3115a2::CONVERSION_TIME),
            (SensorKind::Opt3001, opt3001::CONVERSION_TIME),
        ] {
            let ready: Vec<usize> = (0..self.parts.len())
                .filter(|&i| self.parts[i].kind == kind && self.parts[i].ready())
                .collect();
            if ready.is_empty() || !on_channel {
                continue;
            }
            on_channel = idle_until(bus, t0 + conversion)?;
            if !on_channel {
                break;
            }
            for i in ready {
                let addr = self.parts[i].addr;
                let r = if kind == SensorKind::Mpl3115a2 {
                    poll_ready(
                        clock,
                        || mpl3115a2::is_ready(bus),
                        READY_POLL_COUNT,
                        READY_POLL,
                    )
                    .and_then(|()| mpl3115a2::fetch(bus))
                    .and_then(|(p, _)| {
                        if (20_000.0..=120_000.0).contains(&p) {
                            Ok(p)
                        } else {
                            Err(SensorError::Invalid(format!(
                                "pressure {p} Pa out of range"
                            )))
                        }
                    })
                    // The 20-bit register: quarters of a pascal.
                    .map(|p| (p, Some((p * 4.0).round() as u32)))
                } else {
                    poll_ready(
                        clock,
                        || opt3001::is_ready(bus, addr),
                        READY_POLL_COUNT,
                        READY_POLL,
                    )
                    .and_then(|()| opt3001::fetch_raw(bus, addr))
                    // The mantissa; in the dark it is too small to tell.
                    .map(|raw| {
                        let mantissa = raw & 0x0FFF;
                        (
                            opt3001::lux(raw),
                            (mantissa >= 64).then_some(u32::from(mantissa)),
                        )
                    })
                };
                if let Some((v, raw)) = self.check(errors, i, r)? {
                    self.measured(i);
                    measured[i].set(kind.metrics()[0], Some(v));
                    if let Some(raw) = raw {
                        self.watch_low_bits(i, raw);
                    }
                }
            }
        }

        let mut values = Values::default();
        for &(metric, i, primary) in &roles {
            let value = measured[i].get(metric);
            if primary {
                values.set(metric, value);
            } else if value.is_some() {
                let id = self.parts[i].id();
                match report.further.iter_mut().find(|(f, _)| *f == id) {
                    Some((_, further)) => further.set(metric, value),
                    None => {
                        let mut further = Values::default();
                        further.set(metric, value);
                        report.further.push((id, further));
                    }
                }
            }
        }
        self.parts.retain(|p| p.present());

        // CO2 last, when due: the LP8 takes about 0.7 s, its waits lent out.
        if let Some(co2) = self.co2.as_mut()
            && on_channel
            && co2.due(clock.now())
        {
            match co2.measure(bus, clock, &mut *idle, values.pressure.or(pressure_hint)) {
                Ok(_) => {}
                Err(co2::Co2Error::Bus(e)) if e.is_fatal() => return Err(e),
                Err(e) => warn!("CO2 Module on channel {channel}: {e}"),
            }
            if co2.gone() {
                info!("CO2 Module on channel {channel} stopped answering");
                self.co2 = None;
            }
        }
        self.voc = voc.take();
        if on_channel {
            self.service_voc(bus, clock, climate)?;
        }
        let now = clock.now();
        values.co2 = self.co2.as_ref().and_then(|c| c.value(now, CO2_MAX_AGE));
        values.voc = self.voc.as_ref().and_then(|v| v.value(now, VOC_MAX_AGE));
        values.eco2 = self.voc.as_ref().and_then(|v| v.eco2(now, VOC_MAX_AGE));

        report.values = values;
        report.duration = clock.now() - started;
        Ok(report)
    }
}

/// An SHT20 in no-hold mode does not acknowledge a read while it converts;
/// try a few times.
fn sht20_fetch(
    clock: &dyn Clock,
    mut fetch: impl FnMut() -> Result<f64, SensorError>,
) -> Result<f64, SensorError> {
    let mut r = fetch();
    for _ in 0..3 {
        if !matches!(r, Err(SensorError::Bus(BusError::AddrNack))) {
            break;
        }
        clock.sleep(SHT20_RETRY);
        r = fetch();
    }
    r
}

/// The sensors on all switch channels.
pub struct Sensors {
    mode: ChannelMode,
    /// Channels with at least one part, in channel order.
    channels: Vec<ChannelSensors>,
    state_dir: Option<PathBuf>,
    /// The latest values of each channel.
    last: Vec<(u8, Values)>,
    /// CO2 and VOC modules of channels forgotten by [`forget`](Self::forget).
    spares: Vec<ChannelSensors>,
}

impl Sensors {
    pub fn new(mode: ChannelMode) -> Self {
        Self {
            mode,
            channels: Vec::new(),
            state_dir: None,
            last: Vec::new(),
            spares: Vec::new(),
        }
    }

    /// Where the LP8 and SGPC3 keep their state between runs.
    pub fn with_state_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.state_dir = dir;
        self
    }

    fn last(&self, channel: u8) -> Option<&Values> {
        self.last
            .iter()
            .find(|(c, _)| *c == channel)
            .map(|(_, v)| v)
    }

    /// Switch the CO2 Module's sensor and charging off (the app stops).
    pub fn stop(&self, bus: &mut dyn I2cBus) {
        let kept = self.spares.iter().filter_map(|c| c.spare_co2.as_ref());
        for co2 in self
            .channels
            .iter()
            .filter_map(|c| c.co2.as_ref())
            .chain(kept)
        {
            let _ = co2.stop(bus);
        }
    }

    /// When [`service`](Self::service) has work next (clock time).
    pub fn next_service(&self) -> Option<Duration> {
        self.channels
            .iter()
            .filter_map(ChannelSensors::next_service)
            .min()
    }

    /// Measure TVOC and run burst steps where due (between cycles).
    pub fn service(&mut self, bus: &mut dyn I2cBus, clock: &dyn Clock) -> Result<(), BusError> {
        let now = clock.now();
        for i in 0..self.channels.len() {
            if !self.channels[i].next_service().is_some_and(|t| t <= now) {
                continue;
            }
            let channel = self.channels[i].channel;
            let climate = self
                .last(channel)
                .and_then(|v| v.temperature.zip(v.humidity));
            match select_channel(bus, channel) {
                Ok(()) => self.channels[i].service(bus, clock, climate)?,
                Err(e) if e.is_fatal() => return Err(e),
                Err(e) => {
                    // The slot is lost; never leave the job due, or the
                    // caller would serve it again at once, forever.
                    debug!("I2C switch did not accept channel {channel}: {e}");
                    self.channels[i].missed(now);
                }
            }
        }
        self.channels.retain(|c| !c.is_empty());
        Ok(())
    }

    pub fn set_mode(&mut self, mode: ChannelMode) {
        self.forget();
        self.mode = mode;
    }

    /// Forget every part found; the next [`detect`](Self::detect) starts
    /// over. Running CO2 and VOC modules are kept aside and taken over when
    /// they are found again: they kept their power on the same bridge.
    pub fn forget(&mut self) {
        self.channels
            .iter()
            .for_each(ChannelSensors::end_collisions);
        // Those of a channel the setting leaves out wait for its return.
        let probed = self.mode.channels();
        self.spares.retain(|s| !probed.contains(&s.channel));
        let running = self
            .channels
            .drain(..)
            .filter(|c| c.co2.is_some() || c.voc.is_some())
            .map(|c| {
                let mut spare = ChannelSensors::new(c.channel, c.state_dir.clone());
                spare.spare_co2 = c.co2;
                spare.spare_voc = c.voc;
                spare
            });
        self.spares.extend(running);
    }

    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    /// Forget the parts on one channel, e.g. after it stopped answering.
    pub fn drop_channel(&mut self, channel: u8) {
        self.channels
            .iter()
            .filter(|c| c.channel == channel)
            .for_each(ChannelSensors::end_collisions);
        self.channels.retain(|c| c.channel != channel);
    }

    /// Which sensor provides each value, ordered by channel and metric.
    pub fn sources(&self) -> Vec<SensorSource> {
        self.channels.iter().flat_map(|c| c.sources()).collect()
    }

    /// Look for parts not found yet on every channel of the mode; already
    /// found parts are left alone, so this can run between measurements.
    /// Returns whether a part was found. `Err` only for transport failures.
    pub fn detect(&mut self, bus: &mut dyn I2cBus, clock: &dyn Clock) -> Result<bool, BusError> {
        let mut found = false;
        for &channel in self.mode.channels() {
            match select_channel(bus, channel) {
                Ok(()) => {}
                Err(e) if e.is_fatal() => return Err(e),
                Err(e) => {
                    debug!("I2C switch did not accept channel {channel}: {e}");
                    continue;
                }
            }
            let index = self.channels.iter().position(|c| c.channel == channel);
            let mut sensors = match index {
                Some(i) => self.channels[i].clone(),
                None => match self.spares.iter().position(|s| s.channel == channel) {
                    Some(i) => self.spares.remove(i),
                    None => ChannelSensors::new(channel, self.state_dir.clone()),
                },
            };
            if !sensors.probe(bus, clock)? {
                continue;
            }
            found = true;
            let mut names: Vec<String> = sensors
                .sources()
                .iter()
                .map(|s| format!("{} {}", s.module.name(), s.sensor))
                .collect();
            names.dedup();
            info!("I2C channel {channel}: {}", names.join(", "));
            match index {
                Some(i) => self.channels[i] = sensors,
                None => {
                    self.channels.push(sensors);
                    self.channels.sort_by_key(|c| c.channel);
                }
            }
        }
        Ok(found)
    }

    /// Run one measurement cycle on every channel. Sensor failures yield
    /// `None` values; `Err` is returned only when the transport failed.
    pub fn measure(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
    ) -> Result<Vec<(u8, CycleReport)>, BusError> {
        self.measure_with(bus, clock, &mut |_, until| {
            clock.sleep_until(until);
            false
        })
    }

    /// Like [`measure`](Self::measure), but the long waits for the slow
    /// sensors go to `idle(bus, until)`, which may use the bus meanwhile (it
    /// returns whether it did, and the switch channel is then selected
    /// again). `until` is in `clock` time. Parts that keep failing are
    /// dropped, and so are channels left without parts.
    pub fn measure_with(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        idle: &mut dyn FnMut(&mut dyn I2cBus, Duration) -> bool,
    ) -> Result<Vec<(u8, CycleReport)>, BusError> {
        let mut reports = Vec::with_capacity(self.channels.len());
        for i in 0..self.channels.len() {
            // Pressure is the same throughout a building: any barometer.
            let pressure = self.last.iter().find_map(|(_, v)| v.pressure);
            let climate = self
                .last(self.channels[i].channel)
                .and_then(|v| v.temperature.zip(v.humidity));
            let sensors = &mut self.channels[i];
            let report = sensors.measure_with(bus, clock, idle, pressure, climate)?;
            let channel = sensors.channel;
            self.last.retain(|(c, _)| *c != channel);
            self.last.push((channel, report.values));
            reports.push((channel, report));
        }
        self.channels.retain(|c| !c.is_empty());
        // A channel no longer measured must not lend its pressure to the LP8.
        let channels = &self.channels;
        self.last
            .retain(|(c, _)| channels.iter().any(|ch| ch.channel == *c));
        Ok(reports)
    }
}

fn poll_ready(
    clock: &dyn Clock,
    mut ready: impl FnMut() -> Result<bool, BusError>,
    attempts: usize,
    interval: Duration,
) -> Result<(), SensorError> {
    for i in 0..attempts {
        if ready()? {
            return Ok(());
        }
        if i + 1 < attempts {
            clock.sleep(interval);
        }
    }
    Err(SensorError::NotReady)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::bus::mock::{
        MockBus, MockClock, SharedEnv, SimMpl3115a2, SimOpt3001, SimSht20, SimSht30, SimTmp112,
        Transaction,
    };
    use crate::model::ClimateRevision;

    fn env() -> SharedEnv {
        Arc::new(Mutex::new(Values {
            temperature: Some(23.5),
            humidity: Some(41.0),
            illuminance: Some(512.0),
            pressure: Some(98_765.25),
            co2: None,
            voc: None,
            eco2: None,
        }))
    }

    fn assert_close(a: Option<f64>, b: f64, tol: f64) {
        match a {
            Some(a) => assert!((a - b).abs() <= tol, "{a} != {b}"),
            None => panic!("value missing, expected {b}"),
        }
    }

    fn modules(sensors: &Sensors) -> Vec<(u8, ModuleKind)> {
        crate::model::modules(&sensors.sources())
    }

    /// The only channel's report.
    fn single(reports: Vec<(u8, CycleReport)>) -> CycleReport {
        assert_eq!(reports.len(), 1, "{reports:?}");
        reports
            .into_iter()
            .next()
            .map(|(_, r)| r)
            .unwrap_or_default()
    }

    /// Humidity, Lux Meter and Barometer Tags.
    fn attach_tags(bus: &mut MockBus, channel: usize, env: SharedEnv) {
        bus.attach(channel, 0x40, Box::new(SimSht20::new(env.clone())));
        bus.attach(channel, 0x44, Box::new(SimOpt3001::new(env.clone())));
        bus.attach(channel, 0x60, Box::new(SimMpl3115a2::new(env)));
    }

    #[test]
    fn detects_r2_and_measures() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        assert!(sensors.detect(&mut bus, &clock)?);
        assert_eq!(modules(&sensors), vec![(0, ModuleKind::ClimateModuleR2)]);
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let v = report.values;
        assert_close(v.temperature, 23.5, 0.01);
        assert_close(v.humidity, 41.0, 0.01);
        assert_close(v.illuminance, 512.0, 0.1);
        assert_close(v.pressure, 98_765.25, 0.01);
        Ok(())
    }

    #[test]
    fn slow_sensor_waits_are_lent_out_and_the_channel_restored() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 1, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        bus.log.clear();
        let lent = std::cell::RefCell::new(Vec::new());
        let mut idle = |bus: &mut dyn I2cBus, until: Duration| {
            lent.borrow_mut().push(until);
            clock.sleep_until(until);
            // Someone else uses the bus on another channel.
            let _ = select_channel(bus, 0);
            true
        };
        let report = single(sensors.measure_with(&mut bus, &clock, &mut idle)?);
        assert_eq!(
            lent.borrow().len(),
            3,
            "the barometer's reset, then its conversion and the light sensor's"
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.values.pressure.is_some() && report.values.illuminance.is_some());
        lent.borrow_mut().clear();
        single(sensors.measure_with(&mut bus, &clock, &mut idle)?);
        assert_eq!(lent.borrow().len(), 2, "no reset in later cycles");
        Ok(())
    }

    /// Fails the switch write that follows an idle hook which used the bus.
    struct SwitchFailsAfterIdle<'a> {
        inner: &'a mut MockBus,
        fail: Arc<std::sync::atomic::AtomicBool>,
    }

    impl I2cBus for SwitchFailsAfterIdle<'_> {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            if addr == SWITCH_ADDR && self.fail.swap(false, std::sync::atomic::Ordering::Relaxed) {
                return Err(BusError::AddrNack);
            }
            self.inner.write(addr, data)
        }
        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.inner.read(addr, buf)
        }
        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.inner.write_read(addr, wr, rd)
        }
        fn recover(&mut self) -> Result<(), BusError> {
            Ok(())
        }
        fn info(&self) -> &crate::model::DeviceInfo {
            self.inner.info()
        }
    }

    #[test]
    fn a_failed_reselect_after_idle_does_not_read_the_other_channel() -> Result<(), BusError> {
        let other: SharedEnv = Arc::new(Mutex::new(Values {
            illuminance: Some(9999.0),
            pressure: Some(90_000.0),
            ..Values::default()
        }));
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        bus.attach(1, 0x44, Box::new(SimOpt3001::new(other.clone())));
        bus.attach(1, 0x60, Box::new(SimMpl3115a2::new(other)));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        sensors.measure(&mut bus, &clock)?;
        let fail = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut faulty = SwitchFailsAfterIdle {
            inner: &mut bus,
            fail: fail.clone(),
        };
        let report = single(
            sensors.measure_with(&mut faulty, &clock, &mut |bus, until| {
                clock.sleep_until(until);
                let _ = select_channel(bus, 1);
                fail.store(true, std::sync::atomic::Ordering::Relaxed);
                true
            })?,
        );
        assert_eq!(
            report.values.pressure, None,
            "not the other channel's 900 hPa"
        );
        assert_eq!(report.values.illuminance, None);
        assert!(
            report.values.temperature.is_some(),
            "read before the idle wait"
        );
        assert_eq!(sensors.sources().len(), 4, "no part blamed for the switch");
        Ok(())
    }

    /// Acknowledges every command but never returns a measurement.
    struct Mute;

    impl crate::bus::mock::SimDevice for Mute {
        fn write(&mut self, _data: &[u8]) -> Result<(), BusError> {
            Ok(())
        }
        fn read(&mut self, _buf: &mut [u8]) -> Result<(), BusError> {
            Err(BusError::DataNack)
        }
    }

    #[test]
    fn a_part_that_never_measures_is_dropped() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(0, 0x45, Box::new(Mute));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(sensors.sources().len(), 2, "taken for an SHT30");
        for _ in 1..PART_GIVE_UP {
            sensors.measure(&mut bus, &clock)?;
        }
        assert!(!sensors.is_empty(), "still trying");
        sensors.measure(&mut bus, &clock)?;
        assert!(
            sensors.is_empty(),
            "dropped although its set-up always works"
        );
        Ok(())
    }

    #[test]
    fn detects_r1_on_channel_1() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R1, 1, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(modules(&sensors), vec![(1, ModuleKind::ClimateModuleR1)]);
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 23.5, 0.07);
        assert_close(report.values.humidity, 41.0, 0.1);
        Ok(())
    }

    #[test]
    fn the_same_tag_on_both_channels() -> Result<(), BusError> {
        let tag = |t: f64, rh: f64| -> SharedEnv {
            Arc::new(Mutex::new(Values {
                temperature: Some(t),
                humidity: Some(rh),
                ..Values::default()
            }))
        };
        // The I2C switch keeps the two SHT20 at 0x40 apart.
        let mut bus = MockBus::new();
        bus.attach(0, 0x40, Box::new(SimSht20::new(tag(21.0, 40.0))));
        bus.attach(1, 0x40, Box::new(SimSht20::new(tag(8.0, 85.0))));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(
            modules(&sensors),
            vec![(0, ModuleKind::HumidityTag), (1, ModuleKind::HumidityTag)]
        );
        let sources = sensors.sources();
        assert_eq!(
            crate::model::source_label(&sources, Metric::Humidity, 1, None, "channel {n}")
                .as_deref(),
            Some("Humidity Tag, channel 1"),
            "the same name on both channels: the channel tells them apart"
        );
        let reports = sensors.measure(&mut bus, &clock)?;
        let (_, indoor) = &reports[0];
        let (_, outdoor) = &reports[1];
        assert_close(indoor.values.humidity, 40.0, 0.1);
        assert_close(outdoor.values.humidity, 85.0, 0.1);
        assert_close(outdoor.values.temperature, 8.0, 0.05);
        Ok(())
    }

    #[test]
    fn climate_module_and_tags_on_two_channels() -> Result<(), BusError> {
        let outdoor: SharedEnv = Arc::new(Mutex::new(Values {
            temperature: Some(12.25),
            humidity: Some(70.0),
            illuminance: Some(9000.0),
            pressure: Some(98_000.0),
            co2: None,
            voc: None,
            eco2: None,
        }));
        let mut bus = MockBus::with_climate(ClimateRevision::R1, 0, env());
        attach_tags(&mut bus, 1, outdoor);
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(
            modules(&sensors),
            vec![
                (0, ModuleKind::ClimateModuleR1),
                (1, ModuleKind::HumidityTag),
                (1, ModuleKind::LuxMeterTag),
                (1, ModuleKind::BarometerTag),
            ]
        );
        let tag_temperature = sensors
            .sources()
            .into_iter()
            .find(|s| s.channel == 1 && s.metric == Metric::Temperature);
        assert_eq!(
            tag_temperature.map(|s| (s.module, s.sensor, s.address)),
            Some((ModuleKind::HumidityTag, "SHT20".to_string(), 0x40))
        );
        let reports = sensors.measure(&mut bus, &clock)?;
        assert_eq!(reports.len(), 2);
        let (ch0, indoor) = &reports[0];
        let (ch1, tags) = &reports[1];
        assert_eq!((*ch0, *ch1), (0, 1));
        assert!(indoor.errors.is_empty() && tags.errors.is_empty());
        assert_close(indoor.values.temperature, 23.5, 0.07);
        assert_close(tags.values.temperature, 12.25, 0.05);
        assert_close(tags.values.humidity, 70.0, 0.1);
        assert_close(tags.values.illuminance, 9000.0, 10.0);
        assert_close(tags.values.pressure, 98_000.0, 0.5);
        Ok(())
    }

    #[test]
    fn a_tag_plugged_in_later_is_found_by_the_next_detect() -> Result<(), BusError> {
        let e = env();
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, e.clone());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        assert!(!sensors.detect(&mut bus, &clock)?, "nothing new");
        bus.attach(1, 0x44, Box::new(SimOpt3001::new(e)));
        assert!(sensors.detect(&mut bus, &clock)?);
        assert_eq!(
            modules(&sensors),
            vec![
                (0, ModuleKind::ClimateModuleR2),
                (1, ModuleKind::LuxMeterTag)
            ]
        );
        Ok(())
    }

    #[test]
    fn an_unplugged_tag_is_dropped_after_repeated_failures() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        attach_tags(&mut bus, 1, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        sensors.measure(&mut bus, &clock)?;
        bus.detach_all(1);
        for _ in 0..PART_GIVE_UP {
            let reports = sensors.measure(&mut bus, &clock)?;
            assert!(reports.iter().any(|(c, r)| *c == 0 && !r.values.is_empty()));
        }
        assert_eq!(modules(&sensors), vec![(0, ModuleKind::ClimateModuleR2)]);
        Ok(())
    }

    #[test]
    fn a_lux_meter_tag_at_0x45_is_not_taken_for_an_sht30() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(1, 0x45, Box::new(SimOpt3001::new(env())));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        let sources = sensors.sources();
        assert_eq!(sources.len(), 1, "{sources:?}");
        assert_eq!(
            (sources[0].metric, sources[0].module, sources[0].address),
            (Metric::Illuminance, ModuleKind::LuxMeterTag, 0x45)
        );
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.illuminance, 512.0, 0.5);
        Ok(())
    }

    #[test]
    fn a_humidity_tag_r4_with_an_sht30_at_0x44() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(0, 0x44, Box::new(SimSht30::new(env())));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let sources = sensors.sources();
        assert_eq!(sources.len(), 2, "{sources:?}");
        assert!(sources.iter().all(|s| s.module == ModuleKind::HumidityTag
            && s.sensor == "SHT30"
            && s.address == 0x44));
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 23.5, 0.01);
        assert_close(report.values.humidity, 41.0, 0.01);
        Ok(())
    }

    /// A Lux Meter Tag whose first ID read fails with a bus error.
    struct OptIdFailsOnce {
        opt: SimOpt3001,
        failed: bool,
    }

    impl crate::bus::mock::SimDevice for OptIdFailsOnce {
        fn write(&mut self, data: &[u8]) -> Result<(), BusError> {
            if data == [0x7F] && !self.failed {
                self.failed = true;
                return Err(BusError::ArbitrationLost);
            }
            crate::bus::mock::SimDevice::write(&mut self.opt, data)
        }

        fn read(&mut self, buf: &mut [u8]) -> Result<(), BusError> {
            crate::bus::mock::SimDevice::read(&mut self.opt, buf)
        }
    }

    #[test]
    fn a_lux_meter_tag_at_0x44_is_not_taken_for_an_sht30() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        let opt = OptIdFailsOnce {
            opt: SimOpt3001::new(env()),
            failed: false,
        };
        bus.attach(0, 0x44, Box::new(opt));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let sources = sensors.sources();
        assert!(sources.iter().all(|s| s.sensor != "SHT30"), "{sources:?}");
        sensors.detect(&mut bus, &clock)?;
        let found: Vec<_> = sensors
            .sources()
            .iter()
            .map(|s| (s.module, s.address))
            .collect();
        assert_eq!(found, vec![(ModuleKind::LuxMeterTag, 0x44)]);
        Ok(())
    }

    /// Simulated HDC2080. A write to register 0x0F (start a measurement)
    /// stores the temperature and humidity from `env` in the result
    /// registers 0x00 to 0x03, as the chip does after measuring.
    struct SimHdc2080 {
        env: SharedEnv,
        pointer: u8,
        data: [u8; 4],
    }

    impl crate::bus::mock::SimDevice for SimHdc2080 {
        fn write(&mut self, data: &[u8]) -> Result<(), BusError> {
            self.pointer = *data.first().ok_or(BusError::DataNack)?;
            if let [0x0F, _] = data
                && let Ok(v) = self.env.lock()
            {
                let raw = |x: f64| (x * 65536.0).round().clamp(0.0, 65535.0) as u16;
                let t = raw((v.temperature.unwrap_or(22.0) + 40.62) / 165.0).to_le_bytes();
                let rh = raw(v.humidity.unwrap_or(45.0) / 100.0).to_le_bytes();
                self.data = [t[0], t[1], rh[0], rh[1]];
            }
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8]) -> Result<(), BusError> {
            for (i, b) in buf.iter_mut().enumerate() {
                *b = match self.pointer.wrapping_add(i as u8) {
                    r @ 0x00..=0x03 => self.data[usize::from(r)],
                    0xFC => 0x49,
                    0xFD => 0x54,
                    _ => 0,
                };
            }
            Ok(())
        }
    }

    #[test]
    fn a_humidity_tag_r2_with_an_hdc2080_is_measured() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(
            0,
            0x40,
            Box::new(SimHdc2080 {
                env: env(),
                pointer: 0,
                data: [0; 4],
            }),
        );
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let sources = sensors.sources();
        assert_eq!(sources.len(), 2, "{sources:?}");
        assert!(sources.iter().all(|s| s.module == ModuleKind::HumidityTag
            && s.sensor == "HDC2080"
            && s.address == 0x40));
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 23.5, 0.02);
        assert_close(report.values.humidity, 41.0, 0.02);
        Ok(())
    }

    /// Simulated HTS221. Like the real chip, a read moves on to the next
    /// register only when bit 7 of the register number was set. Its
    /// calibration makes each raw value 100 times the temperature or humidity.
    struct SimHts221 {
        env: SharedEnv,
        pointer: u8,
        step: bool,
    }

    impl crate::bus::mock::SimDevice for SimHts221 {
        fn write(&mut self, data: &[u8]) -> Result<(), BusError> {
            let reg = *data.first().ok_or(BusError::DataNack)?;
            self.pointer = reg & 0x7F;
            self.step = reg & 0x80 != 0;
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8]) -> Result<(), BusError> {
            const CAL: [u8; 16] = [
                0x00, 0xC8, 0x00, 0x20, 0x00, 0x0C, 0, 0, 0, 0, 0x10, 0x27, 0, 0, 0x10, 0x27,
            ];
            let v = self.env.lock().map(|v| *v).unwrap_or_default();
            let raw = |x: Option<f64>| ((x.unwrap_or(0.0) * 100.0).round() as i16).to_le_bytes();
            let (h, t) = (raw(v.humidity), raw(v.temperature));
            for (i, b) in buf.iter_mut().enumerate() {
                let reg = if self.step {
                    self.pointer.wrapping_add(i as u8)
                } else {
                    self.pointer
                };
                *b = match reg {
                    0x0F => 0xBC,
                    0x27 => 0x03,
                    0x28..=0x2B => [h[0], h[1], t[0], t[1]][usize::from(reg - 0x28)],
                    0x30..=0x3F => CAL[usize::from(reg - 0x30)],
                    _ => 0,
                };
            }
            Ok(())
        }
    }

    #[test]
    fn a_humidity_tag_r1_with_an_hts221_is_measured() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(
            1,
            0x5F,
            Box::new(SimHts221 {
                env: env(),
                pointer: 0,
                step: false,
            }),
        );
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        let sources = sensors.sources();
        assert_eq!(sources.len(), 2, "{sources:?}");
        assert!(sources.iter().all(|s| s.channel == 1
            && s.module == ModuleKind::HumidityTag
            && s.sensor == "HTS221"
            && s.address == 0x5F));
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 23.5, 0.05);
        assert_close(report.values.humidity, 41.0, 0.05);
        Ok(())
    }

    #[test]
    fn a_temperature_tag_at_0x49_next_to_a_humidity_tag() -> Result<(), BusError> {
        let tag: SharedEnv = Arc::new(Mutex::new(Values {
            temperature: Some(5.5),
            humidity: Some(80.0),
            ..Values::default()
        }));
        let mut bus = MockBus::new();
        bus.attach(0, 0x49, Box::new(SimTmp112::new(tag.clone())));
        bus.attach(0, 0x40, Box::new(SimSht20::new(tag)));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        // Not a Climate Module R1: its TMP112 sits at 0x48.
        assert_eq!(
            modules(&sensors),
            vec![
                (0, ModuleKind::HumidityTag),
                (0, ModuleKind::TemperatureTag)
            ]
        );
        let t = sensors
            .sources()
            .into_iter()
            .find(|s| s.metric == Metric::Temperature);
        assert_eq!(
            t.map(|s| (s.module, s.sensor, s.address)),
            Some((ModuleKind::TemperatureTag, "TMP112".to_string(), 0x49))
        );
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 5.5, 0.07);
        assert_close(report.values.humidity, 80.0, 0.1);
        Ok(())
    }

    #[test]
    fn an_sht20_a_tmp112_and_a_lux_meter_tag_at_0x45_are_three_tags() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(0, 0x48, Box::new(SimTmp112::new(env())));
        bus.attach(0, 0x40, Box::new(SimSht20::new(env())));
        bus.attach(0, 0x45, Box::new(SimOpt3001::new(env())));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(
            modules(&sensors),
            vec![
                (0, ModuleKind::HumidityTag),
                (0, ModuleKind::TemperatureTag),
                (0, ModuleKind::LuxMeterTag)
            ]
        );
        Ok(())
    }

    #[test]
    fn a_climate_module_r1_stays_one_when_a_part_drops_out() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R1, 0, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(modules(&sensors), vec![(0, ModuleKind::ClimateModuleR1)]);
        bus.detach(0, 0x60);
        for _ in 0..=PART_GIVE_UP {
            sensors.measure(&mut bus, &clock)?;
        }
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(modules(&sensors), vec![(0, ModuleKind::ClimateModuleR1)]);
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert_close(report.values.temperature, 23.5, 0.07);
        assert!(report.further.is_empty(), "{:?}", report.further);
        Ok(())
    }

    #[test]
    fn a_humidity_tag_and_a_temperature_tag_are_tags() -> Result<(), BusError> {
        let tag = |t: f64, rh: f64| -> SharedEnv {
            Arc::new(Mutex::new(Values {
                temperature: Some(t),
                humidity: Some(rh),
                ..Values::default()
            }))
        };
        let mut bus = MockBus::new();
        bus.attach(0, 0x40, Box::new(SimSht20::new(tag(19.0, 60.0))));
        bus.attach(0, 0x48, Box::new(SimTmp112::new(tag(21.0, 0.0))));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let sources: Vec<_> = sensors
            .sources()
            .into_iter()
            .map(|s| (s.metric, s.module, s.sensor_id))
            .collect();
        assert_eq!(
            sources,
            vec![
                (Metric::Temperature, ModuleKind::TemperatureTag, None),
                (
                    Metric::Temperature,
                    ModuleKind::HumidityTag,
                    Some("sht20-40".into())
                ),
                (Metric::Humidity, ModuleKind::HumidityTag, None),
            ]
        );
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 21.0, 0.07);
        assert_close(report.values.humidity, 60.0, 0.1);
        assert_close(further(&report, "sht20-40").temperature, 19.0, 0.05);
        Ok(())
    }

    #[test]
    fn the_default_address_wins_when_both_answer() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R1, 0, env());
        bus.attach(0, 0x49, Box::new(SimTmp112::new(env())));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let t = sensors
            .sources()
            .into_iter()
            .find(|s| s.metric == Metric::Temperature);
        assert_eq!(
            t.map(|s| (s.module, s.address)),
            Some((ModuleKind::ClimateModuleR1, 0x48))
        );
        Ok(())
    }

    fn further(report: &CycleReport, id: &str) -> Values {
        report
            .further
            .iter()
            .find(|(f, _)| f == id)
            .map(|(_, v)| *v)
            .unwrap_or_default()
    }

    #[test]
    fn tags_next_to_a_climate_module_r2_are_measured_too() -> Result<(), BusError> {
        let tag = |t: f64, rh: f64| -> SharedEnv {
            Arc::new(Mutex::new(Values {
                temperature: Some(t),
                humidity: Some(rh),
                ..Values::default()
            }))
        };
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        bus.attach(0, 0x40, Box::new(SimSht20::new(tag(19.0, 60.0))));
        bus.attach(0, 0x48, Box::new(SimTmp112::new(tag(21.0, 0.0))));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let sources: Vec<_> = sensors
            .sources()
            .into_iter()
            .map(|s| (s.metric, s.module, s.sensor_id))
            .collect();
        let id = |s: &str| Some(s.to_string());
        assert_eq!(
            sources,
            vec![
                (Metric::Temperature, ModuleKind::ClimateModuleR2, None),
                (
                    Metric::Temperature,
                    ModuleKind::TemperatureTag,
                    id("tmp112-48")
                ),
                (Metric::Temperature, ModuleKind::HumidityTag, id("sht20-40")),
                (Metric::Humidity, ModuleKind::ClimateModuleR2, None),
                (Metric::Humidity, ModuleKind::HumidityTag, id("sht20-40")),
                (Metric::Illuminance, ModuleKind::ClimateModuleR2, None),
                (Metric::Pressure, ModuleKind::ClimateModuleR2, None),
            ]
        );
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 23.5, 0.01);
        assert_close(report.values.humidity, 41.0, 0.01);
        assert_eq!(report.further.len(), 2, "{:?}", report.further);
        let tmp112 = further(&report, "tmp112-48");
        assert_close(tmp112.temperature, 21.0, 0.07);
        assert_eq!(tmp112.humidity, None);
        let sht20 = further(&report, "sht20-40");
        assert_close(sht20.temperature, 19.0, 0.05);
        assert_close(sht20.humidity, 60.0, 0.1);
        Ok(())
    }

    #[test]
    fn the_channel_value_stays_with_its_sensor_when_another_is_plugged_in() -> Result<(), BusError>
    {
        let tag = |t: f64, rh: f64| -> SharedEnv {
            Arc::new(Mutex::new(Values {
                temperature: Some(t),
                humidity: Some(rh),
                ..Values::default()
            }))
        };
        let mut bus = MockBus::new();
        bus.attach(0, 0x40, Box::new(SimSht20::new(tag(19.0, 60.0))));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert_close(report.values.temperature, 19.0, 0.05);

        // A TMP112 comes before the SHT20 in the order, but plugged in later
        // it is a further sensor: the channel's temperature keeps its sensor.
        bus.attach(0, 0x49, Box::new(SimTmp112::new(tag(25.0, 0.0))));
        sensors.detect(&mut bus, &clock)?;
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 19.0, 0.05);
        assert_close(report.values.humidity, 60.0, 0.1);
        assert_close(further(&report, "tmp112-49").temperature, 25.0, 0.07);
        assert!(further(&report, "sht20-40").temperature.is_none());
        Ok(())
    }

    #[test]
    fn two_tags_of_a_kind_on_one_channel() -> Result<(), BusError> {
        let tag = |t: f64, lux: f64| -> SharedEnv {
            Arc::new(Mutex::new(Values {
                temperature: Some(t),
                illuminance: Some(lux),
                ..Values::default()
            }))
        };
        let mut bus = MockBus::new();
        bus.attach(1, 0x44, Box::new(SimOpt3001::new(tag(0.0, 100.0))));
        bus.attach(1, 0x45, Box::new(SimOpt3001::new(tag(0.0, 2000.0))));
        bus.attach(1, 0x48, Box::new(SimTmp112::new(tag(10.0, 0.0))));
        bus.attach(1, 0x49, Box::new(SimTmp112::new(tag(30.0, 0.0))));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel1);
        sensors.detect(&mut bus, &clock)?;
        assert_eq!(
            modules(&sensors),
            vec![
                (1, ModuleKind::TemperatureTag),
                (1, ModuleKind::LuxMeterTag)
            ]
        );
        let ids: Vec<_> = sensors
            .sources()
            .into_iter()
            .map(|s| (s.metric, s.address, s.sensor_id))
            .collect();
        assert_eq!(
            ids,
            vec![
                (Metric::Temperature, 0x48, None),
                (Metric::Temperature, 0x49, Some("tmp112-49".into())),
                (Metric::Illuminance, 0x44, None),
                (Metric::Illuminance, 0x45, Some("opt3001-45".into())),
            ]
        );
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_close(report.values.temperature, 10.0, 0.07);
        assert_close(report.values.illuminance, 100.0, 0.5);
        assert_close(further(&report, "tmp112-49").temperature, 30.0, 0.07);
        assert_close(further(&report, "opt3001-45").illuminance, 2000.0, 2.0);
        Ok(())
    }

    #[test]
    fn channel_mode_limits_the_search() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        attach_tags(&mut bus, 1, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel1);
        sensors.detect(&mut bus, &clock)?;
        assert!(sensors.sources().iter().all(|s| s.channel == 1));
        Ok(())
    }

    #[test]
    fn sources_name_the_sensor_and_address_per_value() -> Result<(), BusError> {
        let clock = MockClock::new();
        let mut r1 = Sensors::new(ChannelMode::Auto);
        r1.detect(
            &mut MockBus::with_climate(ClimateRevision::R1, 0, env()),
            &clock,
        )?;
        let t = r1
            .sources()
            .into_iter()
            .find(|s| s.metric == Metric::Temperature);
        assert_eq!(
            t.map(|s| (s.sensor, s.address)),
            Some(("TMP112".to_string(), 0x48))
        );
        let mut r2 = Sensors::new(ChannelMode::Auto);
        r2.detect(
            &mut MockBus::with_climate(ClimateRevision::R2, 0, env()),
            &clock,
        )?;
        let sources = r2.sources();
        assert_eq!(sources.iter().filter(|s| s.sensor == "SHT30").count(), 2);
        assert_eq!(sources.len(), 4);
        Ok(())
    }

    #[test]
    fn no_module() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        assert!(!sensors.detect(&mut bus, &clock)?);
        assert!(sensors.is_empty());
        Ok(())
    }

    #[test]
    fn steady_state_cycle_is_about_one_second() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        sensors.measure(&mut bus, &clock)?; // first cycle includes the barometer reset
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(
            report.duration <= Duration::from_millis(1000),
            "{:?}",
            report.duration
        );
        Ok(())
    }

    #[test]
    fn steady_state_sequence_matches_drivers() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        sensors.measure(&mut bus, &clock)?;
        bus.log.clear();
        sensors.measure(&mut bus, &clock)?;
        assert_eq!(
            bus.log,
            vec![
                Transaction::Write(0x70, vec![0x01]),
                Transaction::Write(0x45, vec![0x24, 0x00]),
                Transaction::Write(0x44, vec![0x01, 0xCA, 0x10]),
                Transaction::Write(0x60, vec![0x26, 0x3A]),
                Transaction::Read(0x45, 6),
                Transaction::WriteRead(0x60, vec![0x00], 1),
                Transaction::WriteRead(0x60, vec![0x01], 5),
                Transaction::WriteRead(0x44, vec![0x01], 2),
                Transaction::WriteRead(0x44, vec![0x00], 2),
            ]
        );
        Ok(())
    }

    #[test]
    fn failed_sensor_is_reinitialised_next_cycle() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        sensors.measure(&mut bus, &clock)?;
        // Fail the SHT30 trigger (second transaction after the switch write).
        bus.inject = vec![];
        bus.log.clear();
        let mut faulty = FailNth {
            inner: &mut bus,
            n: 1,
        };
        let report = single(sensors.measure(&mut faulty, &clock)?);
        assert_eq!(report.values.temperature, None);
        assert_eq!(report.errors.len(), 1);
        assert!(report.values.pressure.is_some());
        bus.log.clear();
        let report = single(sensors.measure(&mut bus, &clock)?);
        assert!(report.values.temperature.is_some());
        assert!(
            bus.log
                .contains(&Transaction::Write(0x45, vec![0x30, 0xA2]))
        );
        Ok(())
    }

    #[test]
    fn fatal_error_propagates() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        bus.inject = vec![BusError::Hid("gone".into())];
        assert!(matches!(
            sensors.measure(&mut bus, &clock),
            Err(BusError::Hid(_))
        ));
        Ok(())
    }

    /// Wraps a bus and fails the n-th transaction (0-based) with a NACK.
    struct FailNth<'a> {
        inner: &'a mut MockBus,
        n: usize,
    }

    impl FailNth<'_> {
        fn tick(&mut self) -> Result<(), BusError> {
            let fail = self.n == 0;
            self.n = self.n.wrapping_sub(1);
            if fail {
                Err(BusError::AddrNack)
            } else {
                Ok(())
            }
        }
    }

    impl I2cBus for FailNth<'_> {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            self.tick()?;
            self.inner.write(addr, data)
        }
        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.tick()?;
            self.inner.read(addr, buf)
        }
        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.tick()?;
            self.inner.write_read(addr, wr, rd)
        }
        fn recover(&mut self) -> Result<(), BusError> {
            Ok(())
        }
        fn info(&self) -> &crate::model::DeviceInfo {
            self.inner.info()
        }
    }

    /// Run measurement cycles every `step` of clock time until `until`.
    fn cycles(
        sensors: &mut Sensors,
        bus: &mut MockBus,
        clock: &MockClock,
        step: Duration,
        until: Duration,
    ) -> Result<Vec<Values>, BusError> {
        let mut out = Vec::new();
        while clock.now() < until {
            for (_, report) in sensors.measure(bus, clock)? {
                out.push(report.values);
            }
            sensors.service(bus, clock)?;
            clock.sleep(step);
        }
        Ok(out)
    }

    #[test]
    fn co2_after_the_first_charge_with_the_state_handed_back() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        let lp8 = crate::bus::mock::attach_co2_module(&mut bus, 0);
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        assert!(
            modules(&sensors).contains(&(0, ModuleKind::Co2Module)),
            "{:?}",
            modules(&sensors)
        );
        // Nothing while the capacitor charges for the first minute.
        let early = cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            Duration::from_secs(50),
        )?;
        assert!(early.iter().all(|v| v.co2.is_none()));
        let later = cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            Duration::from_secs(130),
        )?;
        assert_eq!(later.last().and_then(|v| v.co2), Some(650.0));
        let writes = lp8.lock().map(|l| l.writes.clone()).unwrap_or_default();
        assert!(writes.len() >= 3, "{writes:?}");
        // Initial first, then sequential with the state the last reply gave.
        assert_eq!(writes[0].0, 0x10);
        assert!(writes[1..].iter().all(|w| w.0 == 0x20));
        assert_eq!(writes[2].1[0], writes[1].1[0].wrapping_add(1));
        // The barometer on the channel compensates: 98 765 Pa in 0.1 hPa.
        assert_eq!(writes[1].2, 9877);
        Ok(())
    }

    #[test]
    fn a_co2_module_waits_while_its_channel_is_left_out() -> Result<(), BusError> {
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
        crate::bus::mock::attach_co2_module(&mut bus, 1);
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto);
        sensors.detect(&mut bus, &clock)?;
        let interval = Duration::from_secs(20);
        cycles(
            &mut sensors,
            &mut bus,
            &clock,
            interval,
            Duration::from_secs(90),
        )?;
        for mode in [ChannelMode::Channel0, ChannelMode::Auto] {
            sensors.set_mode(mode);
            sensors.detect(&mut bus, &clock)?;
        }
        // It kept its charge: the next cycle measures, not one in a minute.
        let reports = sensors.measure(&mut bus, &clock)?;
        assert!(
            reports
                .iter()
                .any(|(c, r)| *c == 1 && r.values.co2.is_some()),
            "{reports:?}"
        );
        Ok(())
    }

    #[test]
    fn co2_state_survives_a_restart_and_a_fault_starts_over() -> Result<(), BusError> {
        let Ok(dir) = tempfile::tempdir() else {
            panic!("no temp dir");
        };
        let mut bus = MockBus::new();
        let lp8 = crate::bus::mock::attach_co2_module(&mut bus, 1);
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto).with_state_dir(Some(dir.path().into()));
        sensors.detect(&mut bus, &clock)?;
        cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            Duration::from_secs(90),
        )?;
        assert!(dir.path().join("lp8-channel1.txt").exists());

        // A new run (the app restarted) continues from the stored state.
        let mut sensors = Sensors::new(ChannelMode::Auto).with_state_dir(Some(dir.path().into()));
        sensors.detect(&mut bus, &clock)?;
        let before = lp8.lock().map(|l| l.writes.len()).unwrap_or(0);
        let until = clock.now() + Duration::from_secs(90);
        cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            until,
        )?;
        let writes = lp8.lock().map(|l| l.writes.clone()).unwrap_or_default();
        assert_eq!(writes[before].0, 0x20, "sequential after the restart");

        // A fault the datasheet answers with a power cycle: initial again,
        // and no value from the faulty measurement.
        if let Ok(mut l) = lp8.lock() {
            l.status = [crate::sensors::lp8::status0::ALGORITHM, 0];
        }
        let n = writes.len();
        let until = clock.now() + Duration::from_secs(20);
        cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            until,
        )?;
        if let Ok(mut l) = lp8.lock() {
            l.status = [0, 0];
        }
        let until = clock.now() + Duration::from_secs(40);
        cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            until,
        )?;
        let writes = lp8.lock().map(|l| l.writes.clone()).unwrap_or_default();
        assert_eq!(writes[n].0, 0x20);
        assert_eq!(writes[n + 1].0, 0x10, "initial after the fault: {writes:?}");
        Ok(())
    }

    #[test]
    fn voc_in_ultra_low_power_with_humidity_from_its_channel() -> Result<(), BusError> {
        let Ok(dir) = tempfile::tempdir() else {
            panic!("no temp dir");
        };
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env());
        let sgp = crate::bus::mock::attach_sgp(&mut bus, 0, sgp::Chip::Sgpc3);
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Auto).with_state_dir(Some(dir.path().into()));
        sensors.detect(&mut bus, &clock)?;
        assert!(modules(&sensors).contains(&(0, ModuleKind::VocLpTag)));
        let commands = |sgp: &Arc<Mutex<crate::bus::mock::SimSgp>>| {
            sgp.lock().map(|s| s.commands.clone()).unwrap_or_default()
        };
        let start = commands(&sgp);
        let pos = |cmd: [u8; 2]| start.iter().position(|c| c.0 == cmd);
        // Ultra-low power before the algorithm starts.
        assert_eq!(
            start.iter().find(|c| c.0 == [0x20, 0x9F]).map(|c| c.1),
            Some(Some(0))
        );
        assert!(pos([0x20, 0x9F]) < pos([0x20, 0xAE]));

        // Zeros while preheating are not values.
        if let Ok(mut s) = sgp.lock() {
            s.tvoc = 0;
        }
        let preheat = cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            Duration::from_secs(200),
        )?;
        assert!(preheat.iter().all(|v| v.voc.is_none()), "{preheat:?}");
        if let Ok(mut s) = sgp.lock() {
            s.tvoc = 87;
        }
        let warm = cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            Duration::from_secs(400),
        )?;
        assert_eq!(warm.last().and_then(|v| v.voc), Some(87.0));
        // Measured on the 30 s grid, each with the humidity of 23.5 °C, 41 %.
        let measures: Vec<_> = commands(&sgp)
            .iter()
            .filter(|c| c.0 == [0x20, 0x08])
            .cloned()
            .collect();
        assert!(
            (12..=14).contains(&measures.len()),
            "{} measurements in 400 s",
            measures.len()
        );
        let humidity = commands(&sgp)
            .iter()
            .rev()
            .find(|c| c.0 == [0x20, 0x61])
            .and_then(|c| c.1);
        assert_eq!(
            humidity,
            Some(crate::sensors::sgp::absolute_humidity(23.5, 41.0))
        );
        // After the 5 minute preheat a zero is a value: clean air.
        if let Ok(mut s) = sgp.lock() {
            s.tvoc = 0;
        }
        let clean = cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(20),
            Duration::from_secs(460),
        )?;
        assert_eq!(clean.last().and_then(|v| v.voc), Some(0.0));

        // The baseline is stored after an hour and written back after a restart.
        cycles(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(60),
            Duration::from_secs(3700),
        )?;
        assert!(dir.path().join("sgpc3-channel0.txt").exists());
        if let Ok(mut s) = sgp.lock() {
            s.baseline = 0;
            s.commands.clear();
        }
        let mut sensors = Sensors::new(ChannelMode::Auto).with_state_dir(Some(dir.path().into()));
        sensors.detect(&mut bus, &clock)?;
        let restored = commands(&sgp)
            .iter()
            .find(|c| c.0 == [0x20, 0x1E])
            .and_then(|c| c.1);
        assert_eq!(restored, Some(0x8123));
        Ok(())
    }

    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as u32
        }
    }

    fn anded(noise: &mut Noise, span: u32) -> u32 {
        (390_000 + noise.next() % span) & (390_010 + noise.next() % span)
    }

    #[test]
    fn low_bits_tell_two_ands_from_one_sensor() {
        let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
        let mut lone = LowBits::default();
        for i in 0..2000u32 {
            let raw = 390_000 + i / 4 + noise.next() % 24;
            assert!(!lone.push(raw), "a lone sensor was suspected at {i}");
        }
        let mut steady = LowBits::default();
        for i in 0..500u32 {
            assert!(!steady.push(392 + i % 2));
            assert_eq!(steady.score, 0);
        }
        let mut pair = LowBits::default();
        let mut since = None;
        for i in 0..3000u32 {
            let suspect = pair.push(anded(&mut noise, 64));
            if suspect && since.is_none() {
                since = Some(i);
            }
            assert!(since.is_none() || suspect, "dropped out at {i}");
        }
        assert!(since.is_some_and(|i| (60..300).contains(&i)), "{since:?}");
        let cleared = (0..200u32).find(|_| !pair.push(390_000 + noise.next() % 64));
        assert!(cleared.is_some_and(|i| i < 100), "{cleared:?}");
    }

    #[test]
    fn low_bits_of_a_lone_sensor_stay_quiet() {
        for seed in 1..=4u64 {
            let mut noise = Noise(0x9E37_79B9_7F4A_7C15 ^ (seed * 0x0123_4567_89AB_CDEF));
            let mut drifting = LowBits::default();
            let mut aligned = LowBits::default();
            let mut highest = 0;
            for i in 0..130_000u32 {
                let wobble = noise.next();
                assert!(
                    !drifting.push(390_000 + i / 50 + wobble % 64),
                    "seed {seed}"
                );
                assert!(!aligned.push(392_000 + (wobble >> 8) % 17), "seed {seed}");
                highest = highest.max(drifting.score).max(aligned.score);
            }
            assert!(
                highest < LOW_BITS_SUSPECT - 12,
                "seed {seed}: too close, {highest}"
            );
        }
    }

    #[test]
    fn two_light_sensors_at_one_address_are_reported() -> Result<(), BusError> {
        use crate::bus::mock::SimCollision;
        let module = env();
        let tag: SharedEnv = Arc::new(Mutex::new(Values::default()));
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, module.clone());
        bus.attach(
            0,
            0x44,
            Box::new(SimCollision {
                a: Box::new(SimOpt3001::new(module.clone())),
                b: Box::new(SimOpt3001::new(tag.clone())),
            }),
        );
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let mut noise = Noise(0x2545_F491_4F6C_DD1D);
        for _ in 0..400 {
            if let (Ok(mut m), Ok(mut t)) = (module.lock(), tag.lock()) {
                m.illuminance = Some(400.0 + f64::from(noise.next() % 6000) / 100.0);
                t.illuminance = Some(420.0 + f64::from(noise.next() % 6000) / 100.0);
            }
            sensors.measure(&mut bus, &clock)?;
        }
        assert_eq!(flagged(&sensors), [(Metric::Illuminance, 0x44)]);
        Ok(())
    }

    fn flagged(sensors: &Sensors) -> Vec<(Metric, u8)> {
        sensors
            .sources()
            .iter()
            .filter(|s| s.address_collision)
            .map(|s| (s.metric, s.address))
            .collect()
    }

    fn serve_for(
        sensors: &mut Sensors,
        bus: &mut MockBus,
        clock: &MockClock,
        span: Duration,
        mut vary: impl FnMut(),
    ) -> Result<(), BusError> {
        let end = clock.now() + span;
        while let Some(next) = sensors.next_service().filter(|&t| t < end) {
            clock.sleep_until(next);
            vary();
            sensors.service(bus, clock)?;
        }
        Ok(())
    }

    #[test]
    fn a_burst_reports_two_light_sensors_and_their_parting() -> Result<(), BusError> {
        use crate::bus::mock::SimCollision;
        let module = env();
        let tag = env();
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, module.clone());
        bus.attach(
            0,
            0x44,
            Box::new(SimCollision {
                a: Box::new(SimOpt3001::new(module.clone())),
                b: Box::new(SimOpt3001::new(tag.clone())),
            }),
        );
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        sensors.measure(&mut bus, &clock)?;
        let mut noise = Noise(0x2545_F491_4F6C_DD1D);
        let mut vary = || {
            if let (Ok(mut m), Ok(mut t)) = (module.lock(), tag.lock()) {
                m.illuminance = Some(500.0 + f64::from(noise.next() % 100) / 100.0);
                t.illuminance = Some(530.0 + f64::from(noise.next() % 100) / 100.0);
            }
        };
        serve_for(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(30),
            &mut vary,
        )?;
        assert_eq!(flagged(&sensors), [(Metric::Illuminance, 0x44)]);
        for shared in [&module, &tag] {
            if let Ok(mut v) = shared.lock() {
                v.illuminance = Some(0.0);
            }
        }
        serve_for(
            &mut sensors,
            &mut bus,
            &clock,
            BURST_EVERY + Duration::from_secs(30),
            || {},
        )?;
        assert_eq!(flagged(&sensors), [(Metric::Illuminance, 0x44)]);
        bus.attach(0, 0x44, Box::new(SimOpt3001::new(module.clone())));
        serve_for(
            &mut sensors,
            &mut bus,
            &clock,
            BURST_EVERY + Duration::from_secs(30),
            vary,
        )?;
        assert_eq!(flagged(&sensors), []);
        Ok(())
    }

    #[test]
    fn a_burst_reports_two_barometers() -> Result<(), BusError> {
        use crate::bus::mock::{SimCollision, SimMpl3115a2};
        let module = env();
        let tag = env();
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, module.clone());
        bus.attach(
            0,
            0x60,
            Box::new(SimCollision {
                a: Box::new(SimMpl3115a2::new(module.clone())),
                b: Box::new(SimMpl3115a2::new(tag.clone())),
            }),
        );
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        sensors.measure(&mut bus, &clock)?;
        let mut noise = Noise(0xD1B5_4A32_D192_ED03);
        serve_for(
            &mut sensors,
            &mut bus,
            &clock,
            Duration::from_secs(60),
            || {
                if let (Ok(mut m), Ok(mut t)) = (module.lock(), tag.lock()) {
                    m.pressure = Some(98_000.0 + f64::from(noise.next() % 400) / 4.0);
                    t.pressure = Some(98_040.0 + f64::from(noise.next() % 400) / 4.0);
                }
            },
        )?;
        assert_eq!(flagged(&sensors), [(Metric::Pressure, 0x60)]);
        Ok(())
    }

    #[test]
    fn a_lone_climate_module_with_changing_values_raises_no_warning() -> Result<(), BusError> {
        let module = env();
        let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, module.clone());
        bus.attach(0, 0x48, Box::new(SimTmp112::new(module.clone())));
        let clock = MockClock::new();
        let mut sensors = Sensors::new(ChannelMode::Channel0);
        sensors.detect(&mut bus, &clock)?;
        let mut noise = Noise(0xD1B5_4A32_D192_ED03);
        for i in 0..400u32 {
            if let Ok(mut m) = module.lock() {
                m.temperature =
                    Some(22.0 + f64::from(i) / 100.0 + f64::from(noise.next() % 50) / 100.0);
                m.illuminance = Some(300.0 + f64::from(noise.next() % 30_000) / 100.0);
                m.pressure = Some(97_700.0 + f64::from(noise.next() % 400) / 4.0);
            }
            sensors.measure(&mut bus, &clock)?;
            let sources = sensors.sources();
            assert!(
                sources.iter().all(|s| !s.address_collision),
                "cycle {i}: {sources:?}"
            );
        }
        Ok(())
    }
}
