//! Sensirion SGP30 TVOC and eCO2 sensor (TOWER VOC Tag, 0x58), per
//! Sensirion's embedded-sgp driver.
//!
//! Its dynamic baseline compensation needs `measure_iaq` at a steady 1 s,
//! so its owner serves it on that grid (see `climate`). For the first 15 s
//! after `iaq_init` it reports a fixed 400 ppm and 0 ppb, which are dropped.
//! The baseline the chip learns is read every hour (the first time after
//! 12 h, earlier it is not mature) and put back after a restart if it is
//! less than a week old.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tracing::{debug, info, trace, warn};

use super::crc::crc8;
use super::sgpc3::absolute_humidity;
use crate::bus::{BusError, Clock, I2cBus};

/// The same address as the SGPC3 of the VOC-LP Tag, so a channel carries
/// one of the two.
pub const ADDR: u8 = 0x58;
/// The interval Sensirion asks `measure_iaq` to be called at.
pub const PERIOD: Duration = Duration::from_secs(1);
/// After `iaq_init` the chip reports a fixed 400 ppm and 0 ppb for 15 s.
pub const INIT_PHASE: Duration = Duration::from_secs(15);

const FEATURE_SET: [u8; 2] = [0x20, 0x2F];
const IAQ_INIT: [u8; 2] = [0x20, 0x03];
const MEASURE_IAQ: [u8; 2] = [0x20, 0x08];
const GET_IAQ_BASELINE: [u8; 2] = [0x20, 0x15];
const SET_IAQ_BASELINE: [u8; 2] = [0x20, 0x1E];
const SET_ABSOLUTE_HUMIDITY: [u8; 2] = [0x20, 0x61];

const COMMAND_TIME: Duration = Duration::from_millis(10);
const MEASURE_TIME: Duration = Duration::from_millis(12);
const BASELINE_EVERY: Duration = Duration::from_secs(3600);
/// A baseline read earlier than this is not mature (Sensirion).
const FIRST_BASELINE: Duration = Duration::from_secs(12 * 3600);
const BASELINE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// Ten missed seconds: at this pace three errors would be a blink, and
/// giving up restarts the algorithm.
const GIVE_UP: u8 = 10;

/// Whether an SGP30 answers on the selected channel. The feature set word
/// tells it from the SGPC3: the product type in its top nibble is 0 here
/// and 1 there. A chip older than feature set 0x20 is not taken.
pub fn probe(bus: &mut dyn I2cBus) -> Result<bool, BusError> {
    // Sensirion allows the chip 10 ms for this command.
    let r = bus.write(ADDR, &FEATURE_SET).and_then(|()| {
        std::thread::sleep(Duration::from_millis(10));
        read_words::<1>(bus)
    });
    match r {
        Ok(Some([w])) => Ok(w >> 12 == 0 && w & 0xFF >= 0x20),
        Ok(None) => Ok(false),
        Err(e) if e.is_fatal() => Err(e),
        Err(_) => Ok(false),
    }
}

/// A command with one argument word and its CRC.
fn word(command: [u8; 2], value: u16) -> [u8; 5] {
    let [hi, lo] = value.to_be_bytes();
    [command[0], command[1], hi, lo, crc8(&[hi, lo], 0xFF)]
}

/// A command with two argument words, each with its CRC.
fn words2(command: [u8; 2], a: u16, b: u16) -> [u8; 8] {
    let [a_hi, a_lo] = a.to_be_bytes();
    let [b_hi, b_lo] = b.to_be_bytes();
    [
        command[0],
        command[1],
        a_hi,
        a_lo,
        crc8(&[a_hi, a_lo], 0xFF),
        b_hi,
        b_lo,
        crc8(&[b_hi, b_lo], 0xFF),
    ]
}

/// Read `N` words of three bytes each (one or two); `None` when the CRC of
/// any of them does not match.
fn read_words<const N: usize>(bus: &mut dyn I2cBus) -> Result<Option<[u16; N]>, BusError> {
    const { assert!(N <= 2) };
    let mut buf = [0u8; 6];
    bus.read(ADDR, &mut buf[..N * 3])?;
    let mut words = [0u16; N];
    for (word, chunk) in words.iter_mut().zip(buf.as_chunks::<3>().0) {
        if crc8(chunk, 0xFF) != 0 {
            return Ok(None);
        }
        *word = u16::from_be_bytes([chunk[0], chunk[1]]);
    }
    Ok(Some(words))
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Write the `name=value` lines of the state file, atomically (through a
/// temporary file).
fn write_state(path: &Path, fields: &[(&str, u64)]) -> std::io::Result<()> {
    let text: String = fields.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path))
}

/// The value of a field of the state file; `None` when the file or the
/// field is missing or unreadable.
fn read_state(path: &Path, name: &str) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix(name).and_then(|v| v.strip_prefix('=')))
        .and_then(|v| v.trim().parse::<u64>().ok())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Iaq {
    /// ppb
    pub tvoc: f64,
    /// ppm
    pub eco2: f64,
}

#[derive(Clone, Debug)]
pub struct Sgp30 {
    channel: u8,
    /// Clock time of the next measurement.
    next: Duration,
    /// Clock time the baseline is next stored.
    baseline_at: Duration,
    /// Clock time of the `iaq_init`.
    started: Duration,
    value: Option<(Iaq, Duration)>,
    /// The absolute humidity the chip was last given.
    humidity_sent: Option<u16>,
    failures: u8,
    store: Option<PathBuf>,
}

impl Sgp30 {
    /// Start the algorithm of a sensor found on `channel` (selected), from a
    /// stored baseline when there is a recent one.
    pub fn start(
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        channel: u8,
        store: Option<PathBuf>,
    ) -> Result<Self, BusError> {
        bus.write(ADDR, &IAQ_INIT)?;
        clock.sleep(COMMAND_TIME);
        let now = clock.now();
        let mut sensor = Self {
            channel,
            next: now + PERIOD,
            baseline_at: now + FIRST_BASELINE,
            started: now,
            value: None,
            humidity_sent: None,
            failures: 0,
            store,
        };
        if let Some((eco2, tvoc)) = sensor.stored_baseline() {
            // The chip reports eco2 first but takes tvoc first.
            bus.write(ADDR, &words2(SET_IAQ_BASELINE, tvoc, eco2))?;
            clock.sleep(COMMAND_TIME);
            info!("SGP30 continues from its stored baseline");
            sensor.baseline_at = now + BASELINE_EVERY;
        }
        Ok(sensor)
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
        self.failures >= GIVE_UP
    }

    /// How long the chip still reports its fixed start values, if it does.
    pub fn preheat_left(&self, now: Duration) -> Option<Duration> {
        INIT_PHASE
            .checked_sub(now.saturating_sub(self.started))
            .filter(|left| !left.is_zero())
    }

    /// A measurement slot that could not be served (the channel could not
    /// be selected): counts as a failure, and the grid moves on.
    pub fn missed(&mut self, now: Duration) {
        self.failures = self.failures.saturating_add(1);
        self.advance(now);
    }

    pub fn value(&self, now: Duration, max_age: Duration) -> Option<Iaq> {
        self.value
            .filter(|(_, at)| now.saturating_sub(*at) <= max_age)
            .map(|(v, _)| v)
    }

    /// Measure when due (the channel must be selected), with the humidity of
    /// the channel for compensation if known. `slow_ok`: the humidity may
    /// be written and the baseline read now (between cycles always).
    pub fn service(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        climate: Option<(f64, f64)>,
        slow_ok: bool,
    ) -> Result<Option<Iaq>, BusError> {
        let now = clock.now();
        if !self.due(now) {
            return Ok(None);
        }
        self.advance(now);
        match self.measure(bus, clock, climate, slow_ok) {
            Ok(Some(iaq)) => {
                self.failures = 0;
                if clock.now().saturating_sub(self.started) < INIT_PHASE {
                    return Ok(None);
                }
                self.value = Some((iaq, clock.now()));
                trace!(
                    "SGP30 on channel {}: {} ppb TVOC, {} ppm eCO2",
                    self.channel, iaq.tvoc, iaq.eco2
                );
                if slow_ok && clock.now() >= self.baseline_at {
                    self.baseline_at = clock.now() + BASELINE_EVERY;
                    self.save_baseline(bus, clock)?;
                }
                Ok(Some(iaq))
            }
            // A CRC mismatch.
            Ok(None) => {
                self.failed("CRC mismatch");
                Ok(None)
            }
            Err(e) if e.is_fatal() => Err(e),
            Err(e) => {
                self.failed(&e.to_string());
                Ok(None)
            }
        }
    }

    fn advance(&mut self, now: Duration) {
        self.next += PERIOD;
        if self.next <= now {
            self.next = now + PERIOD;
        }
    }

    fn failed(&mut self, why: &str) {
        self.failures = self.failures.saturating_add(1);
        // The chip may have restarted: give it the humidity again.
        self.humidity_sent = None;
        debug!("SGP30 on channel {} failed: {why}", self.channel);
    }

    /// `Ok(None)`: the reply did not pass its CRC.
    fn measure(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        climate: Option<(f64, f64)>,
        slow_ok: bool,
    ) -> Result<Option<Iaq>, BusError> {
        // 0 switches the compensation off, which is right without data.
        let humidity = climate.map_or(0, |(t, rh)| absolute_humidity(t, rh));
        if slow_ok && self.humidity_sent != Some(humidity) {
            bus.write(ADDR, &word(SET_ABSOLUTE_HUMIDITY, humidity))?;
            clock.sleep(COMMAND_TIME);
            self.humidity_sent = Some(humidity);
        }
        bus.write(ADDR, &MEASURE_IAQ)?;
        clock.sleep(MEASURE_TIME);
        Ok(read_words::<2>(bus)?.map(|[eco2, tvoc]| Iaq {
            tvoc: f64::from(tvoc),
            eco2: f64::from(eco2),
        }))
    }

    fn save_baseline(&self, bus: &mut dyn I2cBus, clock: &dyn Clock) -> Result<(), BusError> {
        let Some(path) = &self.store else {
            return Ok(());
        };
        let read = bus.write(ADDR, &GET_IAQ_BASELINE).and_then(|()| {
            clock.sleep(COMMAND_TIME);
            read_words::<2>(bus)
        });
        match read {
            // 0: not learnt yet.
            Ok(Some([eco2, tvoc])) if eco2 != 0 || tvoc != 0 => {
                let fields = [
                    ("eco2_baseline", u64::from(eco2)),
                    ("tvoc_baseline", u64::from(tvoc)),
                    ("saved_ms", unix_ms()),
                ];
                if let Err(e) = write_state(path, &fields) {
                    warn!("cannot store the SGP30 baseline: {e}");
                }
            }
            Ok(_) => {}
            Err(e) if e.is_fatal() => return Err(e),
            Err(e) => debug!("SGP30 baseline not read: {e}"),
        }
        Ok(())
    }

    /// The stored baseline as `(eco2, tvoc)`, if recent and not all zero.
    fn stored_baseline(&self) -> Option<(u16, u16)> {
        let path = self.store.as_ref()?;
        let age = unix_ms().saturating_sub(read_state(path, "saved_ms")?);
        let eco2 = u16::try_from(read_state(path, "eco2_baseline")?).ok()?;
        let tvoc = u16::try_from(read_state(path, "tvoc_baseline")?).ok()?;
        (age <= u64::try_from(BASELINE_MAX_AGE.as_millis()).unwrap_or(0)
            && (eco2 != 0 || tvoc != 0))
            .then_some((eco2, tvoc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Clock;
    use crate::bus::mock::{MockBus, SimSgp30, Transaction, attach_sgp30, attach_sgpc3};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    type Test = Result<(), Box<dyn std::error::Error>>;

    struct Rig {
        bus: MockBus,
        sim: Arc<Mutex<SimSgp30>>,
        clock: Arc<crate::bus::mock::MockClock>,
        dir: tempfile::TempDir,
    }

    fn rig() -> Result<Rig, Box<dyn std::error::Error>> {
        let mut bus = MockBus::new();
        let sim = attach_sgp30(&mut bus, 0);
        let clock = Arc::new(crate::bus::mock::MockClock::new());
        sim.lock().unwrap_or_else(PoisonError::into_inner).clock = Some(clock.clone());
        crate::climate::select_channel(&mut bus, 0)?;
        Ok(Rig {
            bus,
            sim,
            clock,
            dir: tempfile::tempdir()?,
        })
    }

    impl Rig {
        fn state_file(&self) -> PathBuf {
            self.dir.path().join("sgp30-channel0.txt")
        }

        fn sim(&self) -> MutexGuard<'_, SimSgp30> {
            self.sim.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn start(&mut self) -> Result<Sgp30, BusError> {
            let store = self.state_file();
            Sgp30::start(&mut self.bus, &*self.clock, 0, Some(store))
        }

        /// Call `service` every `tick` for `span`, as the acquisition's wait
        /// loop does; the values come back with the time they arrived.
        fn run(
            &mut self,
            sensor: &mut Sgp30,
            span: Duration,
            tick: Duration,
            climate: Option<(f64, f64)>,
            slow_ok: bool,
        ) -> Result<Vec<(Duration, Option<Iaq>)>, BusError> {
            let end = self.clock.now() + span;
            let mut out = Vec::new();
            while self.clock.now() < end {
                self.clock.sleep(tick);
                let r = sensor.service(&mut self.bus, &*self.clock, climate, slow_ok)?;
                out.push((self.clock.now(), r));
            }
            Ok(out)
        }

        fn commands(&self, command: [u8; 2]) -> usize {
            self.sim()
                .commands
                .iter()
                .filter(|c| **c == command)
                .count()
        }
    }

    const S: Duration = Duration::from_secs(1);
    const TICK: Duration = Duration::from_millis(100);

    #[test]
    fn probe_takes_an_sgp30_and_not_an_sgpc3() -> Test {
        let mut bus = MockBus::new();
        attach_sgpc3(&mut bus, 0);
        attach_sgp30(&mut bus, 1);
        crate::climate::select_channel(&mut bus, 0)?;
        assert!(!probe(&mut bus)?);
        assert!(crate::sensors::sgpc3::probe(&mut bus)?.is_some());
        crate::climate::select_channel(&mut bus, 1)?;
        assert!(probe(&mut bus)?);
        assert!(crate::sensors::sgpc3::probe(&mut bus)?.is_none());
        let mut empty = MockBus::new();
        crate::climate::select_channel(&mut empty, 0)?;
        assert!(!probe(&mut empty)?);
        Ok(())
    }

    #[test]
    fn words_carry_a_crc() {
        assert_eq!(
            word(SET_ABSOLUTE_HUMIDITY, 0),
            [0x20, 0x61, 0x00, 0x00, 0x81]
        );
        // The feature set the simulation answers with: 00 22.
        let [_, _, hi, lo, crc] = word(FEATURE_SET, 0x0022);
        assert_eq!(crc8(&[hi, lo, crc], 0xFF), 0);
    }

    #[test]
    fn state_round_trip() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sgp30-channel0.txt");
        assert_eq!(read_state(&path, "eco2_baseline"), None);
        write_state(&path, &[("eco2_baseline", 33_043), ("saved_ms", 12)])?;
        assert_eq!(read_state(&path, "eco2_baseline"), Some(33_043));
        assert_eq!(read_state(&path, "saved_ms"), Some(12));
        assert_eq!(read_state(&path, "missing"), None);
        Ok(())
    }

    #[test]
    fn values_only_after_the_init_phase() -> Test {
        let mut rig = rig()?;
        let mut sensor = rig.start()?;
        let started = rig.clock.now();
        let early = rig.run(&mut sensor, 14 * S, TICK, None, true)?;
        assert!(early.iter().all(|(_, v)| v.is_none()));
        assert!(rig.sim().measured_at.len() >= 13);
        let late = rig.run(&mut sensor, 4 * S, TICK, None, true)?;
        let values: Vec<_> = late.iter().filter_map(|(_, v)| *v).collect();
        assert!(!values.is_empty());
        assert!(values.iter().all(|v| *v
            == Iaq {
                tvoc: 35.0,
                eco2: 420.0
            }));
        assert!(sensor.preheat_left(started + 16 * S).is_none());
        assert!(sensor.preheat_left(started + 5 * S).is_some());
        Ok(())
    }

    #[test]
    fn measures_every_second() -> Test {
        let mut rig = rig()?;
        let mut sensor = rig.start()?;
        rig.run(&mut sensor, 60 * S, TICK, None, true)?;
        let at = rig.sim().measured_at.clone();
        assert!((59..=61).contains(&at.len()), "{}", at.len());
        for pair in at.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(
                gap >= Duration::from_millis(800) && gap <= Duration::from_millis(1200),
                "{gap:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn baseline_is_written_back_tvoc_first() -> Test {
        let mut rig = rig()?;
        write_state(
            &rig.state_file(),
            &[
                ("eco2_baseline", 1),
                ("tvoc_baseline", 2),
                ("saved_ms", unix_ms()),
            ],
        )?;
        rig.start()?;
        assert_eq!(rig.sim().baseline, (1, 2));
        let crc = |w: [u8; 2]| crc8(&w, 0xFF);
        let expected = vec![
            0x20,
            0x1E,
            0x00,
            0x02,
            crc([0x00, 0x02]),
            0x00,
            0x01,
            crc([0x00, 0x01]),
        ];
        assert!(rig.bus.log.contains(&Transaction::Write(0x58, expected)));
        Ok(())
    }

    #[test]
    fn first_baseline_after_12_hours() -> Test {
        let mut rig = rig()?;
        let mut sensor = rig.start()?;
        let tick = Duration::from_millis(500);
        rig.run(&mut sensor, 12 * 3600 * S - 60 * S, tick, None, true)?;
        assert!(!rig.state_file().exists());
        rig.run(&mut sensor, 65 * S, tick, None, true)?;
        assert_eq!(read_state(&rig.state_file(), "eco2_baseline"), Some(35346));
        assert_eq!(read_state(&rig.state_file(), "tvoc_baseline"), Some(35636));
        assert!(read_state(&rig.state_file(), "saved_ms").is_some());
        Ok(())
    }

    #[test]
    fn restored_baseline_is_stored_again_after_an_hour() -> Test {
        let mut rig = rig()?;
        write_state(
            &rig.state_file(),
            &[
                ("eco2_baseline", 1),
                ("tvoc_baseline", 2),
                ("saved_ms", unix_ms()),
            ],
        )?;
        let mut sensor = rig.start()?;
        // The chip learns a new baseline meanwhile.
        rig.sim().baseline = (0x8A12, 0x8B34);
        let tick = Duration::from_millis(500);
        rig.run(&mut sensor, 3600 * S - 60 * S, tick, None, true)?;
        assert_eq!(read_state(&rig.state_file(), "eco2_baseline"), Some(1));
        rig.run(&mut sensor, 65 * S, tick, None, true)?;
        assert_eq!(read_state(&rig.state_file(), "eco2_baseline"), Some(35346));
        Ok(())
    }

    #[test]
    fn a_week_old_or_zero_baseline_is_ignored() -> Test {
        let week = 8 * 24 * 3600 * 1000;
        for (eco2, tvoc, saved) in [(1, 2, unix_ms() - week), (0, 0, unix_ms())] {
            let mut rig = rig()?;
            write_state(
                &rig.state_file(),
                &[
                    ("eco2_baseline", eco2),
                    ("tvoc_baseline", tvoc),
                    ("saved_ms", saved),
                ],
            )?;
            rig.start()?;
            assert_eq!(rig.commands([0x20, 0x1E]), 0);
        }
        Ok(())
    }

    #[test]
    fn humidity_is_sent_when_it_changes() -> Test {
        let mut rig = rig()?;
        let mut sensor = rig.start()?;
        let dry = Some((23.5, 41.0));
        rig.run(&mut sensor, 5 * S, S, dry, true)?;
        assert_eq!(rig.commands([0x20, 0x61]), 1);
        assert_eq!(rig.sim().humidity, Some(absolute_humidity(23.5, 41.0)));
        rig.run(&mut sensor, 3 * S, S, Some((25.0, 60.0)), true)?;
        assert_eq!(rig.commands([0x20, 0x61]), 2);
        rig.run(&mut sensor, 3 * S, S, None, true)?;
        assert_eq!(rig.commands([0x20, 0x61]), 3);
        assert_eq!(rig.sim().humidity, Some(0));
        Ok(())
    }

    #[test]
    fn humidity_waits_for_a_slow_slot() -> Test {
        let mut rig = rig()?;
        let mut sensor = rig.start()?;
        rig.run(&mut sensor, 5 * S, S, Some((23.5, 41.0)), false)?;
        assert_eq!(rig.commands([0x20, 0x61]), 0);
        rig.run(&mut sensor, 2 * S, S, Some((23.5, 41.0)), true)?;
        assert_eq!(rig.commands([0x20, 0x61]), 1);
        Ok(())
    }

    #[test]
    fn gives_up_after_ten_failures() -> Test {
        let mut rig = rig()?;
        let mut sensor = rig.start()?;
        rig.sim().mute = true;
        for n in 1..=10 {
            rig.clock.sleep(S);
            sensor.service(&mut rig.bus, &*rig.clock, None, true)?;
            assert_eq!(sensor.gone(), n == 10, "after {n}");
        }
        Ok(())
    }
}
