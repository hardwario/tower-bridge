//! Sensirion SGPC3 (TOWER VOC-LP Tag) and SGP30 (TOWER VOC Tag), both at
//! 0x58, per Sensirion's embedded-sgp driver. twr-sdk measured the SGPC3
//! every 30 s without switching it to ultra-low power; here the mode is set.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tracing::{debug, info, warn};

use super::crc::crc8;
use crate::bus::{BusError, Clock, I2cBus};
use crate::model::{Metric, ModuleKind};

pub const ADDR: u8 = 0x58;

const FEATURE_SET: [u8; 2] = [0x20, 0x2F];
// The SGPC3's `set_power_mode` with argument 0 (ultra-low power) and its CRC.
const ULTRA_LOW_POWER: [u8; 5] = [0x20, 0x9F, 0x00, 0x00, 0x81];
const INIT_PREHEAT: [u8; 2] = [0x20, 0xAE];
const IAQ_INIT: [u8; 2] = [0x20, 0x03];
const MEASURE: [u8; 2] = [0x20, 0x08];
const GET_BASELINE: [u8; 2] = [0x20, 0x15];
const SET_BASELINE: [u8; 2] = [0x20, 0x1E];
const SET_HUMIDITY: [u8; 2] = [0x20, 0x61];

const COMMAND_TIME: Duration = Duration::from_millis(10);
const BASELINE_EVERY: Duration = Duration::from_secs(3600);
const BASELINE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Sgpc3,
    Sgp30,
}

pub struct Spec {
    pub module: ModuleKind,
    pub name: &'static str,
    pub prefix: &'static str,
    pub metrics: &'static [Metric],
    pub period: Duration,
    init: &'static [&'static [u8]],
    measure_time: Duration,
    words: usize,
    /// While the algorithm starts the sensor reads 0 ppb: not a value.
    pub preheat: Duration,
    first_baseline: Duration,
    give_up: u8,
}

impl Chip {
    pub const fn spec(self) -> Spec {
        match self {
            Chip::Sgpc3 => Spec {
                module: ModuleKind::VocLpTag,
                name: "SGPC3",
                prefix: "sgpc3",
                metrics: &[Metric::Voc],
                period: Duration::from_secs(30),
                init: &[&ULTRA_LOW_POWER, &INIT_PREHEAT],
                measure_time: Duration::from_millis(50),
                words: 1,
                preheat: Duration::from_secs(300),
                first_baseline: BASELINE_EVERY,
                give_up: 3,
            },
            // SGP30 datasheet v1.0: 0 ppb for 15 s after iaq_init. Sensirion's
            // driver integration guide: first baseline after 12 hours.
            Chip::Sgp30 => Spec {
                module: ModuleKind::VocTag,
                name: "SGP30",
                prefix: "sgp30",
                metrics: &[Metric::Voc, Metric::Eco2],
                period: Duration::from_secs(1),
                init: &[&IAQ_INIT],
                measure_time: Duration::from_millis(12),
                words: 2,
                preheat: Duration::from_secs(15),
                first_baseline: Duration::from_secs(12 * 3600),
                give_up: 10,
            },
        }
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn words(command: [u8; 2], values: &[u16]) -> Vec<u8> {
    let mut out = command.to_vec();
    for value in values {
        let [hi, lo] = value.to_be_bytes();
        out.extend([hi, lo, crc8(&[hi, lo], 0xFF)]);
    }
    out
}

fn read_words(bus: &mut dyn I2cBus, count: usize) -> Result<Option<Vec<u16>>, BusError> {
    let mut b = vec![0u8; 3 * count];
    bus.read(ADDR, &mut b)?;
    Ok(b.chunks(3)
        .map(|w| (crc8(w, 0xFF) == 0).then(|| u16::from_be_bytes([w[0], w[1]])))
        .collect())
}

/// Absolute humidity in g/m³ as the sensor takes it (8.8 fixed point; 0
/// switches the compensation off).
pub fn absolute_humidity(celsius: f64, rh_percent: f64) -> u16 {
    let pws = 611.2 * (17.67 * celsius / (243.5 + celsius)).exp();
    let ah = 2.165 * pws * rh_percent / 100.0 / (273.15 + celsius);
    (ah * 256.0).round().clamp(0.0, f64::from(u16::MAX)) as u16
}

/// The chip at 0x58 on the selected channel, if one answers.
pub fn probe(bus: &mut dyn I2cBus) -> Result<Option<Chip>, BusError> {
    let r = bus.write(ADDR, &FEATURE_SET).and_then(|()| {
        std::thread::sleep(COMMAND_TIME);
        read_words(bus, 1)
    });
    // Top nibble: product type (1 SGPC3, 0 SGP30); low byte: feature set.
    match r.map(|w| w.and_then(|w| w.first().copied())) {
        Ok(Some(w)) if w >> 12 == 1 && w & 0x00FF >= 6 => Ok(Some(Chip::Sgpc3)),
        Ok(Some(w)) if w >> 12 == 0 && w & 0x00FF >= 0x20 => Ok(Some(Chip::Sgp30)),
        Ok(_) => Ok(None),
        Err(e) if e.is_fatal() => Err(e),
        Err(_) => Ok(None),
    }
}

#[derive(Clone, Debug)]
pub struct Sgp {
    chip: Chip,
    channel: u8,
    /// Clock time of the next measurement.
    next: Duration,
    /// Clock time the baseline is next stored.
    baseline_at: Duration,
    /// Clock time of the start.
    started: Duration,
    value: Option<(f64, Option<f64>, Duration)>,
    failures: u8,
    store: Option<PathBuf>,
}

impl Sgp {
    /// Start the algorithm on `channel` (selected), from a recent stored baseline if any.
    pub fn start(
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        chip: Chip,
        channel: u8,
        store: Option<PathBuf>,
    ) -> Result<Self, BusError> {
        let spec = chip.spec();
        for command in spec.init {
            bus.write(ADDR, command)?;
            clock.sleep(COMMAND_TIME);
        }
        let now = clock.now();
        let mut sensor = Self {
            chip,
            channel,
            next: now + spec.period,
            baseline_at: now + spec.first_baseline,
            started: now,
            value: None,
            failures: 0,
            store,
        };
        if let Some(baseline) = sensor.stored_baseline() {
            // The SGP30 reads its baseline as eCO2, TVOC and takes it back as
            // TVOC, eCO2 (embedded-sgp, sgp30.c).
            let halves: Vec<u16> = (0..spec.words)
                .rev()
                .map(|i| (baseline >> (16 * i)) as u16)
                .collect();
            bus.write(ADDR, &words(SET_BASELINE, &halves))?;
            clock.sleep(COMMAND_TIME);
            sensor.baseline_at = now + BASELINE_EVERY;
            info!("{} continues from its stored baseline", spec.name);
        }
        Ok(sensor)
    }

    pub fn chip(&self) -> Chip {
        self.chip
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    /// Clock time of the next measurement.
    pub fn next(&self) -> Duration {
        self.next
    }

    pub fn due(&self, now: Duration) -> bool {
        now >= self.next
    }

    pub fn gone(&self) -> bool {
        self.failures >= self.chip.spec().give_up
    }

    /// How long the sensor still preheats (reads 0 ppb), if it does.
    pub fn preheat_left(&self, now: Duration) -> Option<Duration> {
        self.chip
            .spec()
            .preheat
            .checked_sub(now.saturating_sub(self.started))
            .filter(|left| !left.is_zero())
    }

    /// A measurement slot that could not be served (the channel could not
    /// be selected): counts as a failure, and the grid moves on.
    pub fn missed(&mut self, now: Duration) {
        self.failures = self.failures.saturating_add(1);
        while self.next <= now {
            self.next += self.chip.spec().period;
        }
    }

    pub fn value(&self, now: Duration, max_age: Duration) -> Option<f64> {
        self.value
            .filter(|(_, _, at)| now.saturating_sub(*at) <= max_age)
            .map(|(tvoc, _, _)| tvoc)
    }

    pub fn eco2(&self, now: Duration, max_age: Duration) -> Option<f64> {
        self.value
            .filter(|(_, _, at)| now.saturating_sub(*at) <= max_age)
            .and_then(|(_, eco2, _)| eco2)
    }

    /// Measure when due (the channel must be selected), with the humidity
    /// for compensation if known. Keeps to the chip's grid.
    pub fn service(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        climate: Option<(f64, f64)>,
    ) -> Result<Option<f64>, BusError> {
        let now = clock.now();
        if !self.due(now) {
            return Ok(None);
        }
        let spec = self.chip.spec();
        self.next += spec.period;
        if self.next <= now {
            self.next = now + spec.period;
        }
        match self.measure(bus, clock, climate) {
            Ok(sample) => {
                self.failures = 0;
                let preheating = clock.now().saturating_sub(self.started) < spec.preheat;
                let sample = sample.filter(|(tvoc, _)| !(preheating && *tvoc == 0.0));
                if let Some((tvoc, eco2)) = sample {
                    self.value = Some((tvoc, eco2, clock.now()));
                }
                if clock.now() >= self.baseline_at {
                    self.baseline_at = clock.now() + BASELINE_EVERY;
                    self.save_baseline(bus, clock);
                }
                Ok(sample.map(|(tvoc, _)| tvoc))
            }
            Err(e) if e.is_fatal() => Err(e),
            Err(e) => {
                self.failures = self.failures.saturating_add(1);
                debug!("{} on channel {} failed: {e}", spec.name, self.channel);
                Ok(None)
            }
        }
    }

    fn measure(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        climate: Option<(f64, f64)>,
    ) -> Result<Option<(f64, Option<f64>)>, BusError> {
        let spec = self.chip.spec();
        let humidity = climate.map_or(0, |(t, rh)| absolute_humidity(t, rh));
        bus.write(ADDR, &words(SET_HUMIDITY, &[humidity]))?;
        clock.sleep(COMMAND_TIME);
        bus.write(ADDR, &MEASURE)?;
        clock.sleep(spec.measure_time);
        let answer = read_words(bus, spec.words)?;
        if answer.is_none() {
            debug!("{} CRC mismatch", spec.name);
        }
        // The SGP30 answers eCO2 first, then TVOC; the SGPC3 only TVOC.
        Ok(answer.as_deref().and_then(|w| {
            w.split_last()
                .map(|(tvoc, eco2)| (f64::from(*tvoc), eco2.first().map(|e| f64::from(*e))))
        }))
    }

    fn save_baseline(&self, bus: &mut dyn I2cBus, clock: &dyn Clock) {
        let Some(path) = &self.store else { return };
        let spec = self.chip.spec();
        let baseline = bus.write(ADDR, &GET_BASELINE).and_then(|()| {
            clock.sleep(COMMAND_TIME);
            read_words(bus, spec.words)
        });
        let baseline =
            baseline.map(|w| w.map(|w| w.iter().rev().fold(0u32, |b, w| b << 16 | u32::from(*w))));
        match baseline {
            // 0: not learnt yet.
            Ok(Some(b)) if b != 0 => {
                let text = format!("baseline={b}\nsaved_ms={}\n", unix_ms());
                let tmp = path.with_extension("tmp");
                if let Err(e) =
                    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path))
                {
                    warn!("cannot store the {} baseline: {e}", spec.name);
                }
            }
            Ok(_) => {}
            Err(e) => debug!("{} baseline not read: {e}", spec.name),
        }
    }

    fn stored_baseline(&self) -> Option<u32> {
        let text = std::fs::read_to_string(self.store.as_ref()?).ok()?;
        let field = |name: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(name).and_then(|v| v.strip_prefix('=')))
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        let age = unix_ms().saturating_sub(field("saved_ms")?);
        let baseline = u32::try_from(field("baseline")?).ok()?;
        (age <= u64::try_from(BASELINE_MAX_AGE.as_millis()).unwrap_or(0) && baseline != 0)
            .then_some(baseline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_carry_a_crc() {
        assert_eq!(words([0x20, 0x9F], &[0]), ULTRA_LOW_POWER);
        // The feature set read from the real tag: 10 06 49.
        assert_eq!(crc8(&[0x10, 0x06], 0xFF), 0x49);
    }

    #[test]
    fn probe_tells_the_chips_apart() -> Result<(), BusError> {
        use crate::bus::mock::{MockBus, attach_sgp};
        let mut bus = MockBus::new();
        attach_sgp(&mut bus, 0, Chip::Sgpc3);
        attach_sgp(&mut bus, 1, Chip::Sgp30);
        let mut found = Vec::new();
        for channel in 0..2 {
            crate::climate::select_channel(&mut bus, channel)?;
            found.push(probe(&mut bus)?);
        }
        assert_eq!(found, [Some(Chip::Sgpc3), Some(Chip::Sgp30)]);
        bus.detach_all(1);
        assert_eq!(probe(&mut bus)?, None);
        Ok(())
    }

    #[test]
    fn absolute_humidity_in_fixed_point() {
        // 25 °C, 50 %: about 11.5 g/m³.
        let ah = f64::from(absolute_humidity(25.0, 50.0)) / 256.0;
        assert!((ah - 11.5).abs() < 0.1, "{ah}");
        assert_eq!(absolute_humidity(20.0, 0.0), 0);
    }
}
