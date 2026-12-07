//! Broadcom APDS-9960 on the TOWER LCD Module: ambient light from its clear channel.

use std::time::Duration;

use super::SensorError;
use crate::bus::{BusError, I2cBus};

const REG_ENABLE: u8 = 0x80;
const REG_ATIME: u8 = 0x81;
const REG_CONTROL: u8 = 0x8F;
const REG_STATUS: u8 = 0x93;
const REG_CDATAL: u8 = 0x94;
const ENABLE_PON: u8 = 0x01;
const ENABLE_AEN: u8 = 0x02;
const AGAIN_MASK: u8 = 0x03;
const AGAIN_1X: u8 = 0;
const AGAIN_4X: u8 = 1;
const ATIME: u8 = 0xDB;
const CYCLES: u16 = 256 - ATIME as u16;
pub const INTEGRATION_MS: f64 = CYCLES as f64 * 2.78;
const FULL_SCALE: u16 = CYCLES * 1024;
/// The datasheet gives no lux conversion; set from one comparison with an OPT3001.
pub const LUX_FACTOR: f64 = 85.0;
/// The ALS integrates continuously; two integrations cover one after a set-up.
pub const CONVERSION_TIME: Duration = Duration::from_millis(220);

pub fn init(bus: &mut dyn I2cBus, addr: u8) -> Result<(), BusError> {
    bus.write(addr, &[REG_ATIME, ATIME])?;
    bus.write(addr, &[REG_CONTROL, AGAIN_4X])?;
    bus.write(addr, &[REG_ENABLE, ENABLE_PON | ENABLE_AEN])
}

pub fn is_ready(bus: &mut dyn I2cBus, addr: u8) -> Result<bool, BusError> {
    let mut status = [0u8];
    bus.write_read(addr, &[REG_STATUS], &mut status)?;
    Ok(status[0] & 0x01 != 0)
}

/// Lux, or `None` while the clear channel is saturated; the gain is set for the next reading.
pub fn fetch(bus: &mut dyn I2cBus, addr: u8) -> Result<Option<f64>, SensorError> {
    let mut control = [0u8];
    bus.write_read(addr, &[REG_CONTROL], &mut control)?;
    let mut data = [0u8; 2];
    bus.write_read(addr, &[REG_CDATAL], &mut data)?;
    let again = control[0] & AGAIN_MASK;
    let (value, next) = lux(u16::from_le_bytes(data), again);
    if next != again {
        bus.write(addr, &[REG_CONTROL, control[0] & !AGAIN_MASK | next])?;
    }
    Ok(value)
}

fn lux(clear: u16, again: u8) -> (Option<f64>, u8) {
    if clear >= FULL_SCALE {
        return (None, AGAIN_1X);
    }
    let next = if again == AGAIN_1X && clear < FULL_SCALE / 8 {
        AGAIN_4X
    } else {
        again
    };
    let gain = f64::from(1u8 << (2 * again));
    (
        Some(f64::from(clear) * LUX_FACTOR / (gain * INTEGRATION_MS)),
        next,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lux_and_gain() {
        let (value, next) = lux(4113, AGAIN_4X);
        assert!((value.unwrap_or_default() - 4113.0 * 85.0 / (4.0 * 102.86)).abs() < 1e-9);
        assert_eq!(next, AGAIN_4X);
        assert_eq!(lux(FULL_SCALE, AGAIN_4X), (None, AGAIN_1X));
        assert_eq!(lux(FULL_SCALE / 8, AGAIN_1X).1, AGAIN_1X);
        assert_eq!(lux(FULL_SCALE / 8 - 1, AGAIN_1X).1, AGAIN_4X);
    }
}
