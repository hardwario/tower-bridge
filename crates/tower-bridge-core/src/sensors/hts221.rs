//! STMicroelectronics HTS221 temperature and humidity sensor (Humidity Tag R1).

use std::time::Duration;

use super::SensorError;
use crate::bus::{BusError, I2cBus};

pub const ADDR: u8 = 0x5F;
pub const REG_WHO_AM_I: u8 = 0x0F;
pub const REG_CTRL_REG1: u8 = 0x20;
pub const REG_CTRL_REG2: u8 = 0x21;
pub const REG_STATUS: u8 = 0x27;
pub const REG_OUT: u8 = 0x28;
pub const REG_CALIBRATION: u8 = 0x30;
pub const WHO_AM_I: u8 = 0xBC;
pub const CTRL_POWER_ON: u8 = 0x84;
pub const CTRL_ONE_SHOT: u8 = 0x01;
pub const STATUS_READY: u8 = 0x03;
pub const BOOT_TIME: Duration = Duration::from_millis(5);
// Setting bit 7 of the register number makes a multi-byte read continue with
// the next registers; without it every byte comes from the same register.
const AUTO_INCREMENT: u8 = 0x80;

pub fn who_am_i(bus: &mut dyn I2cBus) -> Result<u8, BusError> {
    let mut b = [0u8; 1];
    bus.write_read(ADDR, &[REG_WHO_AM_I], &mut b)?;
    Ok(b[0])
}

pub fn power_on(bus: &mut dyn I2cBus) -> Result<(), BusError> {
    bus.write(ADDR, &[REG_CTRL_REG1, CTRL_POWER_ON])
}

pub fn trigger(bus: &mut dyn I2cBus) -> Result<(), BusError> {
    bus.write(ADDR, &[REG_CTRL_REG2, CTRL_ONE_SHOT])
}

pub fn is_ready(bus: &mut dyn I2cBus) -> Result<bool, BusError> {
    let mut b = [0u8; 1];
    bus.write_read(ADDR, &[REG_STATUS], &mut b)?;
    Ok(b[0] & STATUS_READY == STATUS_READY)
}

pub fn fetch(bus: &mut dyn I2cBus) -> Result<(f64, f64), SensorError> {
    let mut out = [0u8; 4];
    bus.write_read(ADDR, &[REG_OUT | AUTO_INCREMENT], &mut out)?;
    let mut cal = [0u8; 16];
    bus.write_read(ADDR, &[REG_CALIBRATION | AUTO_INCREMENT], &mut cal)?;
    decode(&out, &cal)
}

pub fn decode(out: &[u8; 4], cal: &[u8; 16]) -> Result<(f64, f64), SensorError> {
    let i16_at = |b: &[u8], i: usize| f64::from(i16::from_le_bytes([b[i], b[i + 1]]));
    let h0 = f64::from(cal[0]) / 2.0;
    let h1 = f64::from(cal[1]) / 2.0;
    let t0 = f64::from(u16::from(cal[5] & 0x03) << 8 | u16::from(cal[2])) / 8.0;
    let t1 = f64::from(u16::from(cal[5] >> 2 & 0x03) << 8 | u16::from(cal[3])) / 8.0;
    let (h0_out, h1_out) = (i16_at(cal, 6), i16_at(cal, 10));
    let (t0_out, t1_out) = (i16_at(cal, 12), i16_at(cal, 14));
    if h0_out == h1_out || t0_out == t1_out {
        return Err(SensorError::Invalid("calibration points coincide".into()));
    }
    let rh = h0 + (h1 - h0) * (i16_at(out, 0) - h0_out) / (h1_out - h0_out);
    let t = t0 + (t1 - t0) * (i16_at(out, 2) - t0_out) / (t1_out - t0_out);
    Ok((t, rh))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion() -> Result<(), SensorError> {
        let mut cal = [
            0x28, 0xA0, 0x50, 0x40, 0x00, 0x04, 0x48, 0xF4, 0x00, 0x00, 0x28, 0x23, 0x2C, 0x01,
            0xDC, 0x05,
        ];
        let h = 3000i16.to_le_bytes();
        let t = 900i16.to_le_bytes();
        let out = [h[0], h[1], t[0], t[1]];
        let (t, rh) = decode(&out, &cal)?;
        assert!(
            (t - 25.0).abs() < 1e-9 && (rh - 50.0).abs() < 1e-9,
            "{t} {rh}"
        );
        cal[10] = cal[6];
        cal[11] = cal[7];
        assert!(matches!(decode(&out, &cal), Err(SensorError::Invalid(_))));
        Ok(())
    }
}
