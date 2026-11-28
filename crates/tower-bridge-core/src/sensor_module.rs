//! TOWER Sensor Module: a TCA9534A (0x3E) that switches the supply of
//! terminal VDD and the pull-ups of terminals A and B, and terminal C, which
//! reaches header pin P7 of the Bridge Module (the FT260's GPIOE).
//!
//! Only part of the module works through the Bridge Module (R1.1): header
//! pins P4 and P5, where a Core Module reads terminals A and B (digital,
//! analog, 1-Wire), are not connected on it. What is left are the expander's
//! outputs and input C, which the FT260 reads as a GPIO, by polling, since
//! the pin has no interrupt.
//!
//! Expander pins (schematic rev 1.1): P0 and P1 joined by R22 (10k, so P1
//! follows P0; R1.0 lacks it, which tells the revisions apart), P2 not
//! connected, P3 VDD_EN, P4 56 Ω pull-up on A, P5 4.7 kΩ on A, P6 4.7 kΩ on
//! B, P7 56 Ω on B. Each switches on when low (P-MOSFETs), so 0xFF in the
//! output register is everything off. R1.0 has no VDD switch and no
//! terminal C. On R1.1 terminal C needs R21 fitted and R20 removed; by
//! default that terminal is GND and the pin floats, so reading it is off
//! unless the user turns it on.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::bus::{BusError, I2cBus};
use crate::climate::select_channel;
use crate::relay::absent_on_nack;

/// TCA9534A with A2 and A1 high, A0 low; no other TOWER module uses it.
pub const ADDRESS: u8 = 0x3E;

const REG_INPUT: u8 = 0x00;
const REG_OUTPUT: u8 = 0x01;
const REG_CONFIG: u8 = 0x03;

/// Configuration register: only P1 is an input.
pub const CONFIG: u8 = 0x02;
/// Output register with everything off (and the test pin P0 high).
pub const ALL_OFF: u8 = 0xFF;

/// Output pins; low is on.
pub const P0_TEST: u8 = 1 << 0;
pub const P1_SENSE: u8 = 1 << 1;
pub const VDD: u8 = 1 << 3;
pub const A_56R: u8 = 1 << 4;
pub const A_4K7: u8 = 1 << 5;
pub const B_4K7: u8 = 1 << 6;
pub const B_56R: u8 = 1 << 7;

/// How often input C is read (the acquisition's idle slice).
pub const INPUT_POLL: Duration = Duration::from_millis(25);

/// The pull-up of terminal A or B: off, 4.7 kΩ or 56 Ω, never both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pull {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "4k7")]
    PullUp4k7,
    #[serde(rename = "56r")]
    PullUp56r,
}

impl Pull {
    /// Case-insensitive "off", "4k7" or "56r".
    pub fn parse(s: &str) -> Option<Pull> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Pull::Off),
            "4k7" => Some(Pull::PullUp4k7),
            "56r" => Some(Pull::PullUp56r),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Pull::Off => "off",
            Pull::PullUp4k7 => "4k7",
            Pull::PullUp56r => "56r",
        }
    }

    /// The output pins to pull low for this state.
    fn pins(self, pull_4k7: u8, pull_56r: u8) -> u8 {
        match self {
            Pull::Off => 0,
            Pull::PullUp4k7 => pull_4k7,
            Pull::PullUp56r => pull_56r,
        }
    }

    /// The state an output register shows. Both on (only another program
    /// writes that) is about 55 Ω, so it reads as 56 Ω; the next change
    /// makes the terminal exclusive again.
    fn from_output(out: u8, pull_4k7: u8, pull_56r: u8) -> Pull {
        if out & pull_56r == 0 {
            Pull::PullUp56r
        } else if out & pull_4k7 == 0 {
            Pull::PullUp4k7
        } else {
            Pull::Off
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Revision {
    R1_0,
    R1_1,
}

impl Revision {
    pub fn label(self) -> &'static str {
        match self {
            Revision::R1_0 => "R1.0",
            Revision::R1_1 => "R1.1",
        }
    }
}

/// Whether input C is read, so a front end can say why it is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputStatus {
    /// The setting is off.
    Disabled,
    /// R1.0 has no terminal C.
    NotAvailable,
    /// The backend cannot read the bridge's GPIO (i2c-dev with hid_ft260).
    Unsupported,
    Ok,
}

/// A detected Sensor Module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SensorModuleInfo {
    /// I2C switch channel on the Bridge Module.
    pub channel: u8,
    pub address: u8,
    pub revision: Revision,
    /// Supply on terminal VDD; `None` on R1.0, which cannot switch it.
    pub vdd: Option<bool>,
    pub a: Pull,
    pub b: Pull,
    /// Input C, `true` high; `None` unless `c_status` is `Ok` and two equal
    /// reads have settled it.
    pub c: Option<bool>,
    pub c_status: InputStatus,
}

/// Outputs to change; `None` keeps the current state. Read from JSON by the
/// desktop app's `set_io` command; unknown fields (input C is no output, or
/// a typo) are refused so they cannot pass for a change that was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IoChange {
    pub vdd: Option<bool>,
    pub a: Option<Pull>,
    pub b: Option<Pull>,
}

impl IoChange {
    pub fn is_empty(&self) -> bool {
        self.vdd.is_none() && self.a.is_none() && self.b.is_none()
    }
}

/// What [`SensorModule::check`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Same,
    /// The module had lost its configuration (power, or another module):
    /// set up again, every output off.
    Reinitialised,
    Gone,
}

pub struct SensorModule {
    channel: u8,
    revision: Revision,
    /// Outputs as last written or taken over; `vdd` stays false on R1.0.
    vdd: bool,
    a: Pull,
    b: Pull,
    read_input: bool,
    /// The backend cannot read GPIO: a property of the bridge's backend, so
    /// it survives a re-detection.
    unsupported: bool,
    /// Input C as reported, and the last read, which a change must repeat.
    level: Option<bool>,
    last_read: Option<bool>,
    /// Clock time of the next read of input C.
    next: Duration,
}

impl SensorModule {
    /// Look for a Sensor Module on the given switch channels. One configured
    /// by an earlier run keeps its outputs; any other starts with every
    /// output off. `Ok(None)` when nothing answers.
    pub fn detect(
        bus: &mut dyn I2cBus,
        channels: &[u8],
        read_input_c: bool,
    ) -> Result<Option<Self>, BusError> {
        for &channel in channels {
            if absent_on_nack(select_channel(bus, channel))?.is_none() {
                continue;
            }
            // Nothing is written before this read answered: another device
            // might sit at 0x3E.
            let mut config = [0u8];
            if absent_on_nack(bus.write_read(ADDRESS, &[REG_CONFIG], &mut config))?.is_none() {
                continue;
            }
            let Some(module) = absent_on_nack(Self::set_up(bus, channel, config[0], read_input_c))?
            else {
                continue;
            };
            info!(
                "Sensor Module {} found on I2C channel {channel}",
                module.revision.label()
            );
            return Ok(Some(module));
        }
        Ok(None)
    }

    /// Take the outputs over or switch them all off, then tell the revision
    /// by whether P1 follows P0.
    fn set_up(
        bus: &mut dyn I2cBus,
        channel: u8,
        config: u8,
        read_input_c: bool,
    ) -> Result<Self, BusError> {
        let out = if config == CONFIG {
            // Still powered since an earlier run: nothing is switched.
            let mut out = [0u8];
            bus.write_read(ADDRESS, &[REG_OUTPUT], &mut out)?;
            out[0]
        } else {
            // Outputs off before any pin becomes an output. P1 must be an
            // input for the revision test: an output pin reads back its own level.
            bus.write(ADDRESS, &[REG_OUTPUT, ALL_OFF])?;
            bus.write(ADDRESS, &[REG_CONFIG, CONFIG])?;
            ALL_OFF
        };
        let mut follows = true;
        // P0 low, then high, which is where it stays.
        for p0 in [false, true] {
            let test = if p0 { out | P0_TEST } else { out & !P0_TEST };
            bus.write(ADDRESS, &[REG_OUTPUT, test])?;
            let mut input = [0u8];
            bus.write_read(ADDRESS, &[REG_INPUT], &mut input)?;
            follows &= (input[0] & P1_SENSE != 0) == p0;
        }
        bus.write(ADDRESS, &[REG_CONFIG, CONFIG])?;
        let revision = if follows {
            Revision::R1_1
        } else {
            Revision::R1_0
        };
        Ok(Self {
            channel,
            revision,
            vdd: revision == Revision::R1_1 && out & VDD == 0,
            a: Pull::from_output(out, A_4K7, A_56R),
            b: Pull::from_output(out, B_4K7, B_56R),
            read_input: read_input_c,
            unsupported: false,
            level: None,
            last_read: None,
            next: Duration::ZERO,
        })
    }

    /// The output register for these states, P0 high.
    fn output(&self, vdd: bool, a: Pull, b: Pull) -> u8 {
        let vdd = if vdd && self.revision == Revision::R1_1 {
            VDD
        } else {
            0
        };
        ALL_OFF & !vdd & !a.pins(A_4K7, A_56R) & !b.pins(B_4K7, B_56R)
    }

    /// Change outputs. `vdd` is ignored on R1.0, which has no switch for it
    /// (callers refuse it before).
    pub fn set(&mut self, bus: &mut dyn I2cBus, change: &IoChange) -> Result<(), BusError> {
        let vdd = change.vdd.unwrap_or(self.vdd) && self.revision == Revision::R1_1;
        let a = change.a.unwrap_or(self.a);
        let b = change.b.unwrap_or(self.b);
        select_channel(bus, self.channel)?;
        bus.write(ADDRESS, &[REG_OUTPUT, self.output(vdd, a, b)])?;
        // Again in case the module lost power since: its pins would all be
        // inputs, and the outputs not applied.
        bus.write(ADDRESS, &[REG_CONFIG, CONFIG])?;
        (self.vdd, self.a, self.b) = (vdd, a, b);
        info!(
            "Sensor Module outputs: VDD {}, A {}, B {}",
            if vdd { "on" } else { "off" },
            a.as_str(),
            b.as_str()
        );
        Ok(())
    }

    /// The configuration register; `None` when the module does not answer.
    fn read_config(bus: &mut dyn I2cBus) -> Result<Option<u8>, BusError> {
        let mut config = [0u8];
        Ok(
            absent_on_nack(bus.write_read(ADDRESS, &[REG_CONFIG], &mut config))?
                .map(|()| config[0]),
        )
    }

    /// Whether the module is still there and configured. One that lost its
    /// configuration is detected again, which turns every output off.
    /// The module counts as gone, or as having lost its configuration, only
    /// when two reads of the configuration register in a row say so: one
    /// failed or corrupted read must not drop the module or switch every
    /// output off. Any non-fatal error of the read (a NACK, but also a
    /// timeout or a bus error) counts as `Gone`, through `absent_on_nack`, as
    /// it does for the NFC Tag; after two failed reads the card can vanish
    /// for up to a minute, until the next probe takes the module over again.
    /// A failed I2C switch select is returned as an error instead: it is
    /// about the bus, not the module, and only a fatal error
    /// ([`BusError::is_fatal`]) should end a connection.
    pub fn check(&mut self, bus: &mut dyn I2cBus) -> Result<Check, BusError> {
        select_channel(bus, self.channel)?;
        let mut config = Self::read_config(bus)?;
        if config != Some(CONFIG) {
            // Read again before acting on it: one failed or corrupted read
            // must not drop the module or switch every output off.
            config = Self::read_config(bus)?;
        }
        let config = match config {
            None => return Ok(Check::Gone),
            Some(CONFIG) => return Ok(Check::Same),
            Some(other) => other,
        };
        warn!(
            "Sensor Module on I2C channel {} lost its configuration (0x{config:02x}), \
             probably its power: setting it up again, every output off",
            self.channel
        );
        match Self::detect(bus, &[self.channel], self.read_input)? {
            Some(mut module) => {
                module.unsupported = self.unsupported;
                *self = module;
                Ok(Check::Reinitialised)
            }
            None => Ok(Check::Gone),
        }
    }

    /// Turn reading input C on or off. Either way the level starts over, so
    /// a stale one is never reported.
    pub fn set_read_input(&mut self, on: bool) {
        if on != self.read_input {
            self.read_input = on;
            self.level = None;
            self.last_read = None;
            self.next = Duration::ZERO;
        }
    }

    fn input_status(&self) -> InputStatus {
        if self.revision == Revision::R1_0 {
            InputStatus::NotAvailable
        } else if !self.read_input {
            InputStatus::Disabled
        } else if self.unsupported {
            InputStatus::Unsupported
        } else {
            InputStatus::Ok
        }
    }

    /// Clock time of the next read of input C; `None` while it is not read.
    pub fn next_poll(&self) -> Option<Duration> {
        (self.input_status() == InputStatus::Ok).then_some(self.next)
    }

    /// Read input C when due; returns whether what [`Self::info`] reports
    /// for it changed. A new level counts after two equal reads in a row,
    /// since an unconnected or bouncing input would report noise.
    pub fn poll_input(&mut self, bus: &mut dyn I2cBus, now: Duration) -> Result<bool, BusError> {
        if self.next_poll().is_none_or(|t| now < t) {
            return Ok(false);
        }
        // Moved on whatever happens, or a failing read would be retried at
        // once, forever.
        self.next = now + INPUT_POLL;
        match bus.header_p7() {
            Ok(Some(high)) => {
                let settled = self.last_read == Some(high) && self.level != Some(high);
                self.last_read = Some(high);
                if settled {
                    self.level = Some(high);
                    debug!(
                        "Sensor Module input C {}",
                        if high { "high" } else { "low" }
                    );
                }
                Ok(settled)
            }
            Ok(None) => {
                info!("Sensor Module input C cannot be read: no access to the bridge's GPIO");
                self.unsupported = true;
                self.level = None;
                self.last_read = None;
                Ok(true)
            }
            Err(e) => {
                self.last_read = None;
                if e.is_fatal() {
                    return Err(e);
                }
                debug!("Sensor Module input C: {e}");
                Ok(false)
            }
        }
    }

    pub fn info(&self) -> SensorModuleInfo {
        let c_status = self.input_status();
        SensorModuleInfo {
            channel: self.channel,
            address: ADDRESS,
            revision: self.revision,
            vdd: (self.revision == Revision::R1_1).then_some(self.vdd),
            a: self.a,
            b: self.b,
            c: self.level.filter(|_| c_status == InputStatus::Ok),
            c_status,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::bus::mock::{MockBus, SimSensorModule, Transaction, attach_sensor_module};
    use crate::model::DeviceInfo;

    fn bus_with_module(channel: usize, r1_1: bool) -> (MockBus, Arc<Mutex<SimSensorModule>>) {
        let mut bus = MockBus::new();
        let module = attach_sensor_module(&mut bus, channel, r1_1);
        (bus, module)
    }

    /// The simulated expander's registers: input, output, polarity, config.
    fn regs(module: &Arc<Mutex<SimSensorModule>>) -> [u8; 4] {
        module.lock().map(|m| m.regs).unwrap_or_default()
    }

    fn detected(
        bus: &mut dyn I2cBus,
        channels: &[u8],
        read_input_c: bool,
    ) -> Result<SensorModule, BusError> {
        match SensorModule::detect(bus, channels, read_input_c)? {
            Some(module) => Ok(module),
            None => panic!("Sensor Module not detected"),
        }
    }

    fn set_p7(bus: &MockBus, level: Option<bool>) {
        if let Ok(mut p7) = bus.p7.lock() {
            *p7 = level;
        }
    }

    #[test]
    fn detects_r1_1_by_p1_following_p0() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_module(1, true);
        let module = detected(&mut bus, &[0, 1], false)?;
        assert_eq!(
            module.info(),
            SensorModuleInfo {
                channel: 1,
                address: ADDRESS,
                revision: Revision::R1_1,
                vdd: Some(false),
                a: Pull::Off,
                b: Pull::Off,
                c: None,
                c_status: InputStatus::Disabled,
            }
        );
        assert_eq!(regs(&sim)[1..], [ALL_OFF, 0x00, CONFIG]);
        Ok(())
    }

    #[test]
    fn detects_r1_0_where_p1_stays_high() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_module(0, false);
        let info = detected(&mut bus, &[0, 1], false)?.info();
        assert_eq!(info.revision, Revision::R1_0);
        assert_eq!(info.vdd, None, "R1.0 cannot switch VDD");
        assert_eq!(info.c_status, InputStatus::NotAvailable);
        Ok(())
    }

    #[test]
    fn absent_module() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        // A Relay Module's expander answers elsewhere, never at 0x3E.
        bus.attach(
            0,
            crate::relay::ADDR_DEFAULT,
            Box::new(crate::bus::mock::SimTca9534a::new()),
        );
        assert!(SensorModule::detect(&mut bus, &[0, 1], false)?.is_none());
        Ok(())
    }

    #[test]
    fn a_fresh_module_starts_with_every_output_off() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_module(0, true);
        detected(&mut bus, &[0], false)?;
        let writes: Vec<_> = bus
            .log
            .iter()
            .filter(|t| matches!(t, Transaction::Write(a, _) if *a == ADDRESS))
            .cloned()
            .collect();
        // Outputs off before the first pin becomes an output; P1 stays an
        // input for the revision test, which ends with P0 high.
        assert_eq!(
            writes,
            vec![
                Transaction::Write(ADDRESS, vec![REG_OUTPUT, ALL_OFF]),
                Transaction::Write(ADDRESS, vec![REG_CONFIG, CONFIG]),
                Transaction::Write(ADDRESS, vec![REG_OUTPUT, ALL_OFF & !P0_TEST]),
                Transaction::Write(ADDRESS, vec![REG_OUTPUT, ALL_OFF]),
                Transaction::Write(ADDRESS, vec![REG_CONFIG, CONFIG]),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_configured_module_keeps_its_outputs() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_module(0, true);
        let mut module = detected(&mut bus, &[0], false)?;
        let change = IoChange {
            vdd: Some(true),
            a: Some(Pull::PullUp56r),
            b: Some(Pull::PullUp4k7),
        };
        module.set(&mut bus, &change)?;
        let outputs = regs(&sim)[1];

        // An app restart: the expander stayed powered and configured.
        bus.log.clear();
        let again = detected(&mut bus, &[0], false)?;
        let info = again.info();
        assert_eq!(info.revision, Revision::R1_1);
        assert_eq!(
            (info.vdd, info.a, info.b),
            (Some(true), Pull::PullUp56r, Pull::PullUp4k7)
        );
        // Only the test pin P0 moved; VDD, A and B were never switched.
        for t in &bus.log {
            if let Transaction::Write(ADDRESS, data) = t
                && data[0] == REG_OUTPUT
            {
                assert_eq!(data[1] | P0_TEST, outputs, "{data:02x?}");
            }
        }
        assert_eq!(regs(&sim)[1], outputs);
        Ok(())
    }

    #[test]
    fn pull_ups_are_exclusive_per_terminal() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_module(0, true);
        let mut module = detected(&mut bus, &[0], false)?;
        let pulls = |sim: &Arc<Mutex<SimSensorModule>>| {
            let out = regs(sim)[1];
            // Low is on.
            [A_4K7, A_56R, B_4K7, B_56R].map(|m| out & m == 0)
        };

        let a = |p| IoChange {
            a: Some(p),
            ..IoChange::default()
        };
        module.set(&mut bus, &a(Pull::PullUp4k7))?;
        assert_eq!(pulls(&sim), [true, false, false, false]);
        module.set(&mut bus, &a(Pull::PullUp56r))?;
        assert_eq!(pulls(&sim), [false, true, false, false]);

        let b = |p| IoChange {
            b: Some(p),
            ..IoChange::default()
        };
        module.set(&mut bus, &b(Pull::PullUp56r))?;
        assert_eq!(pulls(&sim), [false, true, false, true]);
        module.set(&mut bus, &b(Pull::PullUp4k7))?;
        assert_eq!(pulls(&sim), [false, true, true, false]);
        module.set(&mut bus, &a(Pull::Off))?;
        assert_eq!(pulls(&sim), [false, false, true, false]);
        assert_eq!(
            (module.info().a, module.info().b),
            (Pull::Off, Pull::PullUp4k7)
        );
        Ok(())
    }

    #[test]
    fn vdd_is_p3_low() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_module(0, true);
        let mut module = detected(&mut bus, &[0], false)?;
        let vdd = |on| IoChange {
            vdd: Some(on),
            ..IoChange::default()
        };
        module.set(&mut bus, &vdd(true))?;
        assert_eq!(regs(&sim)[1], ALL_OFF & !VDD);
        assert_eq!(regs(&sim)[3], CONFIG);
        assert_eq!(module.info().vdd, Some(true));
        // The output register first, then the configuration again, in case
        // the module lost power since.
        let writes: Vec<_> = bus.log.iter().rev().take(2).rev().cloned().collect();
        assert_eq!(
            writes,
            vec![
                Transaction::Write(ADDRESS, vec![REG_OUTPUT, ALL_OFF & !VDD]),
                Transaction::Write(ADDRESS, vec![REG_CONFIG, CONFIG]),
            ]
        );
        module.set(&mut bus, &vdd(false))?;
        assert_eq!(regs(&sim)[1], ALL_OFF);
        assert_eq!(module.info().vdd, Some(false));
        Ok(())
    }

    #[test]
    fn a_failed_set_keeps_the_cached_state() -> Result<(), BusError> {
        let (bus, sim) = bus_with_module(0, true);
        let mut bus = Faulty::new(bus);
        let mut module = detected(&mut bus, &[0], false)?;
        let before = module.info();
        // The output register takes the new state; the configuration
        // written after it fails.
        bus.failing_write = Some(vec![REG_CONFIG, CONFIG]);
        let change = IoChange {
            vdd: Some(true),
            a: Some(Pull::PullUp56r),
            b: Some(Pull::PullUp4k7),
        };
        assert!(module.set(&mut bus, &change).is_err());
        assert_eq!(regs(&sim)[1], ALL_OFF & !VDD & !A_56R & !B_4K7);
        assert_eq!(module.info(), before);
        Ok(())
    }

    #[test]
    fn check_reinitialises_a_power_cycled_module() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_module(1, true);
        let mut module = detected(&mut bus, &[0, 1], false)?;
        let change = IoChange {
            vdd: Some(true),
            a: Some(Pull::PullUp56r),
            b: None,
        };
        module.set(&mut bus, &change)?;
        assert_eq!(module.check(&mut bus)?, Check::Same);
        assert_eq!(module.info().vdd, Some(true));

        if let Ok(mut s) = sim.lock() {
            s.power_cycle();
        }
        assert_eq!(module.check(&mut bus)?, Check::Reinitialised);
        let info = module.info();
        assert_eq!((info.channel, info.revision), (1, Revision::R1_1));
        assert_eq!(
            (info.vdd, info.a, info.b),
            (Some(false), Pull::Off, Pull::Off)
        );
        assert_eq!(regs(&sim)[1..], [ALL_OFF, 0x00, CONFIG]);
        Ok(())
    }

    #[test]
    fn check_notices_an_unplugged_module() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_module(0, true);
        let mut module = detected(&mut bus, &[0], false)?;
        bus.detach_all(0);
        assert_eq!(module.check(&mut bus)?, Check::Gone);
        Ok(())
    }

    #[test]
    fn one_bad_read_of_the_configuration_changes_nothing() -> Result<(), BusError> {
        for bad in [Ok(0xFF), Err(BusError::Timeout), Err(BusError::AddrNack)] {
            let (bus, sim) = bus_with_module(0, true);
            let mut bus = Faulty::new(bus);
            let mut module = detected(&mut bus, &[0], false)?;
            let change = IoChange {
                vdd: Some(true),
                a: Some(Pull::PullUp56r),
                b: None,
            };
            module.set(&mut bus, &change)?;
            let output = regs(&sim)[1];

            bus.config_reads = vec![bad.clone()];
            assert_eq!(module.check(&mut bus)?, Check::Same, "{bad:?}");
            assert_eq!(regs(&sim)[1], output, "{bad:?}");
            assert_eq!(module.info().vdd, Some(true), "{bad:?}");
        }
        Ok(())
    }

    #[test]
    fn two_failed_reads_of_the_configuration_mean_gone() -> Result<(), BusError> {
        let (bus, _sim) = bus_with_module(0, true);
        let mut bus = Faulty::new(bus);
        let mut module = detected(&mut bus, &[0], false)?;
        bus.config_reads = vec![Err(BusError::AddrNack), Err(BusError::Timeout)];
        assert_eq!(module.check(&mut bus)?, Check::Gone);
        Ok(())
    }

    #[test]
    fn input_c_needs_two_equal_reads() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_module(0, true);
        set_p7(&bus, Some(true));
        let mut module = detected(&mut bus, &[0], true)?;
        assert_eq!(module.info().c_status, InputStatus::Ok);
        assert_eq!(module.next_poll(), Some(Duration::ZERO));

        let mut now = Duration::ZERO;
        let mut poll = |module: &mut SensorModule, bus: &mut MockBus| {
            let changed = module.poll_input(bus, now);
            now += INPUT_POLL;
            changed
        };
        // One read is not enough for the first level.
        assert!(!poll(&mut module, &mut bus)?);
        assert_eq!(module.info().c, None);
        assert!(poll(&mut module, &mut bus)?);
        assert_eq!(module.info().c, Some(true));

        // A single low read is a glitch.
        set_p7(&bus, Some(false));
        assert!(!poll(&mut module, &mut bus)?);
        set_p7(&bus, Some(true));
        assert!(!poll(&mut module, &mut bus)?);
        assert_eq!(module.info().c, Some(true));

        // Two low reads in a row are a change.
        set_p7(&bus, Some(false));
        assert!(!poll(&mut module, &mut bus)?);
        assert!(poll(&mut module, &mut bus)?);
        assert_eq!(module.info().c, Some(false));
        assert!(!poll(&mut module, &mut bus)?, "no change, no report");
        Ok(())
    }

    #[test]
    fn input_c_is_polled_only_when_due() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_module(0, true);
        set_p7(&bus, Some(true));
        let mut module = detected(&mut bus, &[0], true)?;
        let start = Duration::from_secs(10);
        assert!(!module.poll_input(&mut bus, start)?);
        assert_eq!(module.next_poll(), Some(start + INPUT_POLL));
        // Not due yet: no read, so this does not count as the second one.
        assert!(!module.poll_input(&mut bus, start + INPUT_POLL / 2)?);
        assert_eq!(module.next_poll(), Some(start + INPUT_POLL));
        assert!(module.poll_input(&mut bus, start + INPUT_POLL)?);
        Ok(())
    }

    #[test]
    fn input_c_is_unsupported_without_gpio() -> Result<(), BusError> {
        // `MockBus` reports no GPIO access until a test sets a level, like
        // i2c-dev with the hid_ft260 driver.
        let (mut bus, _sim) = bus_with_module(0, true);
        let mut module = detected(&mut bus, &[0], true)?;
        assert!(
            module.poll_input(&mut bus, Duration::ZERO)?,
            "the status changed"
        );
        let info = module.info();
        assert_eq!((info.c, info.c_status), (None, InputStatus::Unsupported));
        assert_eq!(module.next_poll(), None, "polling stops");
        // The outputs still work.
        let change = IoChange {
            vdd: Some(true),
            ..IoChange::default()
        };
        module.set(&mut bus, &change)?;
        assert_eq!(module.info().vdd, Some(true));
        Ok(())
    }

    #[test]
    fn input_c_is_not_available_on_r1_0() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_module(0, false);
        set_p7(&bus, Some(true));
        let mut module = detected(&mut bus, &[0], true)?;
        assert_eq!(module.next_poll(), None);
        assert!(!module.poll_input(&mut bus, Duration::ZERO)?);
        assert!(!module.poll_input(&mut bus, INPUT_POLL)?);
        let info = module.info();
        assert_eq!((info.c, info.c_status), (None, InputStatus::NotAvailable));
        // Turning the setting off does not hide why: there is no terminal C.
        module.set_read_input(false);
        assert_eq!(module.info().c_status, InputStatus::NotAvailable);
        Ok(())
    }

    #[test]
    fn input_c_is_disabled_until_enabled() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_module(0, true);
        set_p7(&bus, Some(false));
        let mut module = detected(&mut bus, &[0], false)?;
        assert_eq!(module.info().c_status, InputStatus::Disabled);
        assert_eq!(module.next_poll(), None);
        assert!(!module.poll_input(&mut bus, Duration::ZERO)?);
        assert!(!module.poll_input(&mut bus, INPUT_POLL)?);
        assert_eq!(module.info().c, None);

        module.set_read_input(true);
        assert_eq!(module.info().c_status, InputStatus::Ok);
        let start = Duration::from_secs(1);
        assert_eq!(module.next_poll(), Some(Duration::ZERO), "due at once");
        assert!(!module.poll_input(&mut bus, start)?);
        assert!(module.poll_input(&mut bus, start + INPUT_POLL)?);
        assert_eq!(module.info().c, Some(false));

        // Off again: the level is no longer reported, nor polled.
        module.set_read_input(false);
        let info = module.info();
        assert_eq!((info.c, info.c_status), (None, InputStatus::Disabled));
        assert_eq!(module.next_poll(), None);
        // On again: a stale level is not reported before two new reads.
        module.set_read_input(true);
        assert_eq!(module.info().c, None);
        Ok(())
    }

    /// A bus whose GPIO reads fail as queued, and whose writes of one given
    /// command to the module fail.
    struct Faulty {
        bus: MockBus,
        gpio_errors: Vec<BusError>,
        failing_write: Option<Vec<u8>>,
        /// Answers to the next reads of the configuration register, before
        /// the module's own.
        config_reads: Vec<Result<u8, BusError>>,
    }

    impl Faulty {
        fn new(bus: MockBus) -> Self {
            Self {
                bus,
                gpio_errors: Vec::new(),
                failing_write: None,
                config_reads: Vec::new(),
            }
        }
    }

    impl I2cBus for Faulty {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            if addr == ADDRESS && self.failing_write.as_deref() == Some(data) {
                return Err(BusError::DataNack);
            }
            self.bus.write(addr, data)
        }
        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.bus.read(addr, buf)
        }
        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            if addr == ADDRESS && wr == [REG_CONFIG] && !self.config_reads.is_empty() {
                return self.config_reads.remove(0).map(|v| rd.fill(v));
            }
            self.bus.write_read(addr, wr, rd)
        }
        fn recover(&mut self) -> Result<(), BusError> {
            self.bus.recover()
        }
        fn header_p7(&mut self) -> Result<Option<bool>, BusError> {
            if self.gpio_errors.is_empty() {
                self.bus.header_p7()
            } else {
                Err(self.gpio_errors.remove(0))
            }
        }
        fn info(&self) -> &DeviceInfo {
            self.bus.info()
        }
    }

    #[test]
    fn a_failed_poll_moves_its_next_time_on() -> Result<(), BusError> {
        let (bus, _sim) = bus_with_module(0, true);
        set_p7(&bus, Some(true));
        let mut bus = Faulty::new(bus);
        bus.gpio_errors = vec![
            BusError::Protocol("short GPIO report".into()),
            BusError::Hid("unplugged".into()),
        ];
        let mut module = detected(&mut bus, &[0], true)?;
        let start = Duration::from_secs(5);

        // A failed read is not a level, and is not tried again at once.
        assert!(!module.poll_input(&mut bus, start)?);
        assert_eq!(module.next_poll(), Some(start + INPUT_POLL));
        assert_eq!(module.info().c_status, InputStatus::Ok);

        // A transport failure goes up (the bridge is reopened), and the
        // next time moves on all the same.
        let later = start + INPUT_POLL;
        assert!(
            module
                .poll_input(&mut bus, later)
                .is_err_and(|e| e.is_fatal())
        );
        assert_eq!(module.next_poll(), Some(later + INPUT_POLL));

        // Reads after the failures still need two in a row.
        assert!(!module.poll_input(&mut bus, later + INPUT_POLL)?);
        assert!(module.poll_input(&mut bus, later + INPUT_POLL * 2)?);
        assert_eq!(module.info().c, Some(true));
        Ok(())
    }

    #[test]
    fn a_failed_poll_resets_the_debounce() -> Result<(), BusError> {
        let (bus, _sim) = bus_with_module(0, true);
        set_p7(&bus, Some(true));
        let mut bus = Faulty::new(bus);
        let mut module = detected(&mut bus, &[0], true)?;
        let mut now = Duration::ZERO;
        assert!(!module.poll_input(&mut bus, now)?, "high, the first read");
        now += INPUT_POLL;
        bus.gpio_errors
            .push(BusError::Protocol("short GPIO report".into()));
        assert!(!module.poll_input(&mut bus, now)?);
        now += INPUT_POLL;
        // High again, but with a failed read between: not two in a row.
        assert!(!module.poll_input(&mut bus, now)?);
        assert_eq!(module.info().c, None);
        now += INPUT_POLL;
        assert!(module.poll_input(&mut bus, now)?);
        assert_eq!(module.info().c, Some(true));
        Ok(())
    }

    #[test]
    fn pull_parses_and_serializes() -> Result<(), serde_json::Error> {
        assert_eq!(Pull::parse(" 4K7 "), Some(Pull::PullUp4k7));
        assert_eq!(Pull::parse("56R"), Some(Pull::PullUp56r));
        assert_eq!(Pull::parse("Off"), Some(Pull::Off));
        assert_eq!(Pull::parse("4.7k"), None);
        assert_eq!(Pull::parse("on"), None);
        for (pull, text) in [
            (Pull::Off, "off"),
            (Pull::PullUp4k7, "4k7"),
            (Pull::PullUp56r, "56r"),
        ] {
            assert_eq!(pull.as_str(), text);
            assert_eq!(serde_json::to_string(&pull)?, format!("\"{text}\""));
            assert_eq!(serde_json::from_str::<Pull>(&format!("\"{text}\""))?, pull);
        }
        Ok(())
    }

    #[test]
    fn info_serializes_in_snake_case() -> Result<(), serde_json::Error> {
        let info = SensorModuleInfo {
            channel: 0,
            address: ADDRESS,
            revision: Revision::R1_1,
            vdd: Some(false),
            a: Pull::Off,
            b: Pull::PullUp56r,
            c: None,
            c_status: InputStatus::Disabled,
        };
        let json = serde_json::to_string(&info)?;
        assert_eq!(
            json,
            r#"{"channel":0,"address":62,"revision":"r1_1","vdd":false,"a":"off","b":"56r","c":null,"c_status":"disabled"}"#
        );
        assert_eq!(serde_json::from_str::<SensorModuleInfo>(&json)?, info);
        assert_eq!(serde_json::to_string(&Revision::R1_0)?, r#""r1_0""#);
        for (status, text) in [
            (InputStatus::Disabled, "disabled"),
            (InputStatus::NotAvailable, "not_available"),
            (InputStatus::Unsupported, "unsupported"),
            (InputStatus::Ok, "ok"),
        ] {
            assert_eq!(serde_json::to_string(&status)?, format!("\"{text}\""));
        }
        assert_eq!(
            (Revision::R1_0.label(), Revision::R1_1.label()),
            ("R1.0", "R1.1")
        );
        Ok(())
    }

    /// The dashboard's `set_io` command receives its change as JSON (the
    /// Tauri argument): what it leaves out stays, and a field that is no
    /// output (input C) or a typo is refused instead of dropped.
    #[test]
    fn a_change_reads_as_the_dashboard_sends_it() -> Result<(), serde_json::Error> {
        let change: IoChange = serde_json::from_str(r#"{"vdd":true,"a":"4k7"}"#)?;
        assert_eq!(
            change,
            IoChange {
                vdd: Some(true),
                a: Some(Pull::PullUp4k7),
                b: None,
            }
        );
        assert!(serde_json::from_str::<IoChange>("{}")?.is_empty());
        for bad in [
            r#"{"c":true}"#,
            r#"{"vddd":true}"#,
            r#"{"a":"5k"}"#,
            r#"{"vdd":"on"}"#,
        ] {
            assert!(serde_json::from_str::<IoChange>(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn an_empty_change_is_empty() {
        assert!(IoChange::default().is_empty());
        let change = IoChange {
            b: Some(Pull::Off),
            ..IoChange::default()
        };
        assert!(!change.is_empty());
    }
}
