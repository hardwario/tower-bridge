//! TOWER Sensor Module R1.1: a TCA9534A that switches the supply of terminal
//! VDD and the pull-ups of terminals A and B. See docs/hardware.md for what
//! works through the Bridge Module.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::info;

use crate::acquisition::IDLE_SLICE;
use crate::bus::{BusError, I2cBus};
use crate::climate::select_channel;
use crate::relay::absent_on_nack;

pub const ADDRESS: u8 = 0x3E;

const REG_OUTPUT: u8 = 0x01;
const REG_CONFIG: u8 = 0x03;

/// Configuration register: P1 stays an input, every other pin is an output.
/// P1 switches nothing; it is joined to P0 through R22 (10 kΩ).
const CONFIG: u8 = 0x02;
/// Output register with everything off. Each pin drives a P-MOSFET, which
/// conducts when the pin is low, so all pins high switch VDD and every
/// pull-up off.
const ALL_OFF: u8 = 0xFF;
const VDD: u8 = 1 << 3;
const A_56R: u8 = 1 << 4;
const A_4K7: u8 = 1 << 5;
const B_4K7: u8 = 1 << 6;
const B_56R: u8 = 1 << 7;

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

    fn pins(self, pin_4k7: u8, pin_56r: u8) -> u8 {
        match self {
            Pull::Off => 0,
            Pull::PullUp4k7 => pin_4k7,
            Pull::PullUp56r => pin_56r,
        }
    }

    fn from_output(out: u8, pin_4k7: u8, pin_56r: u8) -> Pull {
        if out & pin_56r == 0 {
            Pull::PullUp56r
        } else if out & pin_4k7 == 0 {
            Pull::PullUp4k7
        } else {
            Pull::Off
        }
    }
}

/// Whether input C is read; `Unsupported` with the Linux `hid_ft260` driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputStatus {
    Disabled,
    Unsupported,
    Ok,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SensorModuleInfo {
    /// I2C switch channel on the Bridge Module.
    pub channel: u8,
    pub address: u8,
    pub vdd: bool,
    pub a: Pull,
    pub b: Pull,
    /// Level of input C, once two reads in a row agree.
    pub c: Option<bool>,
    pub c_status: InputStatus,
}

/// Outputs to change; `None` keeps the current state.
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
    /// The module had lost its configuration and was set up again, every
    /// output off.
    Reset,
    Gone,
}

pub struct SensorModule {
    channel: u8,
    vdd: bool,
    a: Pull,
    b: Pull,
    c_status: InputStatus,
    c: Option<bool>,
    c_last: Option<bool>,
    next_c: Duration,
}

fn read(bus: &mut dyn I2cBus, reg: u8) -> Result<u8, BusError> {
    let mut v = [0u8];
    bus.write_read(ADDRESS, &[reg], &mut v)?;
    Ok(v[0])
}

/// Set the outputs to all off before the pins become outputs, so that
/// nothing switches on for a moment while the module is set up.
fn reset(bus: &mut dyn I2cBus) -> Result<(), BusError> {
    bus.write(ADDRESS, &[REG_OUTPUT, ALL_OFF])?;
    bus.write(ADDRESS, &[REG_CONFIG, CONFIG])
}

impl SensorModule {
    fn new(channel: u8, out: u8) -> Self {
        Self {
            channel,
            vdd: out & VDD == 0,
            a: Pull::from_output(out, A_4K7, A_56R),
            b: Pull::from_output(out, B_4K7, B_56R),
            c_status: InputStatus::Disabled,
            c: None,
            c_last: None,
            next_c: Duration::ZERO,
        }
    }

    /// Look for a Sensor Module on the given switch channels. One configured
    /// by an earlier run keeps its outputs; any other starts with every
    /// output off. `Ok(None)` when nothing answers.
    pub fn detect(bus: &mut dyn I2cBus, channels: &[u8]) -> Result<Option<Self>, BusError> {
        for &channel in channels {
            if absent_on_nack(select_channel(bus, channel))?.is_none() {
                continue;
            }
            let Some(config) = absent_on_nack(read(bus, REG_CONFIG))? else {
                continue;
            };
            let out = if config == CONFIG {
                absent_on_nack(read(bus, REG_OUTPUT))?
            } else {
                absent_on_nack(reset(bus))?.map(|()| ALL_OFF)
            };
            let Some(out) = out else {
                continue;
            };
            info!("Sensor Module found on I2C channel {channel}");
            return Ok(Some(Self::new(channel, out)));
        }
        Ok(None)
    }

    pub fn info(&self) -> SensorModuleInfo {
        SensorModuleInfo {
            channel: self.channel,
            address: ADDRESS,
            vdd: self.vdd,
            a: self.a,
            b: self.b,
            c: self.c,
            c_status: self.c_status,
        }
    }

    pub fn set_read_c(&mut self, on: bool) {
        self.c_status = if on {
            InputStatus::Ok
        } else {
            InputStatus::Disabled
        };
        (self.c, self.c_last, self.next_c) = (None, None, Duration::ZERO);
    }

    /// Clock time of the next read of input C, if it is read.
    pub fn next(&self) -> Option<Duration> {
        (self.c_status == InputStatus::Ok).then_some(self.next_c)
    }

    /// Read input C; `true` when [`Self::info`] changed.
    pub fn poll_c(&mut self, bus: &mut dyn I2cBus, now: Duration) -> Result<bool, BusError> {
        self.next_c = now + IDLE_SLICE;
        let Some(level) = bus.header_p7()? else {
            self.c_status = InputStatus::Unsupported;
            self.c = None;
            return Ok(true);
        };
        if self.c_last.replace(level) != Some(level) || self.c == Some(level) {
            return Ok(false);
        }
        self.c = Some(level);
        info!(
            "Sensor Module input C {}",
            if level { "high" } else { "low" }
        );
        Ok(true)
    }

    pub fn set(&mut self, bus: &mut dyn I2cBus, change: &IoChange) -> Result<(), BusError> {
        let vdd = change.vdd.unwrap_or(self.vdd);
        let a = change.a.unwrap_or(self.a);
        let b = change.b.unwrap_or(self.b);
        let out =
            ALL_OFF & !(if vdd { VDD } else { 0 }) & !a.pins(A_4K7, A_56R) & !b.pins(B_4K7, B_56R);
        select_channel(bus, self.channel)?;
        bus.write(ADDRESS, &[REG_OUTPUT, out])?;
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

    /// Whether the module is still there and configured; one that lost its
    /// configuration is set up again with every output off.
    pub fn check(&mut self, bus: &mut dyn I2cBus) -> Result<Check, BusError> {
        select_channel(bus, self.channel)?;
        // A wrong value is read once more before the module is set up again:
        // one corrupted read must not switch VDD and the pull-ups off.
        for _ in 0..2 {
            match absent_on_nack(read(bus, REG_CONFIG))? {
                None => return Ok(Check::Gone),
                Some(CONFIG) => return Ok(Check::Same),
                Some(_) => {}
            }
        }
        reset(bus)?;
        (self.vdd, self.a, self.b) = (false, Pull::Off, Pull::Off);
        info!(
            "Sensor Module on I2C channel {} lost its configuration, every output off",
            self.channel
        );
        Ok(Check::Reset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::mock::{MockBus, SimTca9534a, Transaction};

    const ALL_ON: IoChange = IoChange {
        vdd: Some(true),
        a: Some(Pull::PullUp4k7),
        b: Some(Pull::PullUp56r),
    };

    fn detected(bus: &mut MockBus) -> SensorModule {
        match SensorModule::detect(bus, &[0, 1]) {
            Ok(Some(module)) => module,
            other => panic!(
                "module not detected: {:?}",
                other.map(|m| m.map(|m| m.info()))
            ),
        }
    }

    fn bus_with_module() -> MockBus {
        let mut bus = MockBus::new();
        bus.attach(0, ADDRESS, Box::new(SimTca9534a::new()));
        bus
    }

    #[test]
    fn a_new_module_starts_with_every_output_off() -> Result<(), BusError> {
        let mut bus = bus_with_module();
        let info = detected(&mut bus).info();
        assert_eq!((info.vdd, info.a, info.b), (false, Pull::Off, Pull::Off));
        assert_eq!(read(&mut bus, REG_OUTPUT)?, ALL_OFF);
        assert_eq!(read(&mut bus, REG_CONFIG)?, CONFIG);
        Ok(())
    }

    #[test]
    fn a_configured_module_keeps_its_outputs() -> Result<(), BusError> {
        let mut bus = bus_with_module();
        let mut module = detected(&mut bus);
        module.set(&mut bus, &ALL_ON)?;
        bus.log.clear();
        let again = detected(&mut bus).info();
        assert_eq!(
            (again.vdd, again.a, again.b),
            (true, Pull::PullUp4k7, Pull::PullUp56r)
        );
        let switched = bus
            .log
            .iter()
            .any(|t| matches!(t, Transaction::Write(ADDRESS, _)));
        assert!(!switched, "nothing is switched");
        Ok(())
    }

    #[test]
    fn set_switches_vdd_and_one_pull_up_per_terminal() -> Result<(), BusError> {
        let mut bus = bus_with_module();
        let mut module = detected(&mut bus);
        module.set(&mut bus, &ALL_ON)?;
        assert_eq!(
            read(&mut bus, REG_OUTPUT)?,
            ALL_OFF & !VDD & !A_4K7 & !B_56R
        );
        let a_56r = IoChange {
            a: Some(Pull::PullUp56r),
            ..IoChange::default()
        };
        module.set(&mut bus, &a_56r)?;
        assert_eq!(
            read(&mut bus, REG_OUTPUT)?,
            ALL_OFF & !VDD & !A_56R & !B_56R
        );
        Ok(())
    }

    #[test]
    fn check_resets_a_module_that_lost_its_configuration() -> Result<(), BusError> {
        let mut bus = bus_with_module();
        let mut module = detected(&mut bus);
        module.set(&mut bus, &ALL_ON)?;
        assert_eq!(module.check(&mut bus)?, Check::Same);

        bus.attach(0, ADDRESS, Box::new(SimTca9534a::new()));
        assert_eq!(module.check(&mut bus)?, Check::Reset);
        let info = module.info();
        assert_eq!((info.vdd, info.a, info.b), (false, Pull::Off, Pull::Off));
        assert_eq!(read(&mut bus, REG_OUTPUT)?, ALL_OFF);
        assert_eq!(read(&mut bus, REG_CONFIG)?, CONFIG);

        bus.detach_all(0);
        assert_eq!(module.check(&mut bus)?, Check::Gone);
        Ok(())
    }
}
