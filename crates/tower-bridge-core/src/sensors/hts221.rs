//! STMicroelectronics HTS221 temperature and humidity sensor (TOWER Humidity Tag R1).
//!
//! One-shot measurements, as the other tag drivers: the sensor is powered up
//! once and each measurement is triggered and polled. Unlike twr-sdk it is
//! not switched off between measurements (the bridge has USB power), and the
//! averaging stays at its default. The raw outputs are converted by linear
//! interpolation between two calibration points stored in the chip (ST
//! TN1218), which [`Calibration`] reads once. twr-sdk reports no temperature
//! for this tag, though the chip measures it.

use std::time::Duration;

use super::SensorError;
use crate::bus::{BusError, I2cBus};

pub const ADDR: u8 = 0x5F;
pub const REG_WHO_AM_I: u8 = 0x0F;
pub const WHO_AM_I: u8 = 0xBC;
pub const REG_CTRL1: u8 = 0x20;
pub const REG_CTRL2: u8 = 0x21;
pub const REG_STATUS: u8 = 0x27;
/// H_OUT, then T_OUT, both little endian.
pub const REG_DATA: u8 = 0x28;
/// H0_rH_x2 to T1_OUT: 16 bytes of factory calibration.
pub const REG_CALIBRATION: u8 = 0x30;
/// Bit 7 of the register address makes a multi-byte read step on to the
/// next register; without it the same register is read again.
pub const AUTO_INCREMENT: u8 = 0x80;
/// PD (active) and BDU (the output registers update together), ODR 00 (one-shot).
const POWER_ON: u8 = 0x84;
const ONE_SHOT: u8 = 0x01;
/// T_DA and H_DA.
const DATA_READY: u8 = 0x03;
/// After CTRL_REG1 wakes the chip, before the calibration is read.
pub const BOOT_TIME: Duration = Duration::from_millis(5);

pub fn who_am_i(bus: &mut dyn I2cBus) -> Result<u8, BusError> {
    let mut b = [0u8; 1];
    bus.write_read(ADDR, &[REG_WHO_AM_I], &mut b)?;
    Ok(b[0])
}

pub fn power_on(bus: &mut dyn I2cBus) -> Result<(), BusError> {
    bus.write(ADDR, &[REG_CTRL1, POWER_ON])
}

/// Read the calibration; call it after [`power_on`] and [`BOOT_TIME`].
pub fn calibration(bus: &mut dyn I2cBus) -> Result<Calibration, SensorError> {
    let mut b = [0u8; 16];
    bus.write_read(ADDR, &[REG_CALIBRATION | AUTO_INCREMENT], &mut b)?;
    Calibration::decode(&b)
}

/// Start a measurement of both quantities; the bit clears itself when done.
pub fn trigger(bus: &mut dyn I2cBus) -> Result<(), BusError> {
    bus.write(ADDR, &[REG_CTRL2, ONE_SHOT])
}

/// Whether both the humidity and the temperature are ready.
pub fn is_ready(bus: &mut dyn I2cBus) -> Result<bool, BusError> {
    let mut b = [0u8; 1];
    bus.write_read(ADDR, &[REG_STATUS], &mut b)?;
    Ok(b[0] & DATA_READY == DATA_READY)
}

/// The raw outputs of a triggered measurement: (humidity, temperature).
pub fn fetch_raw(bus: &mut dyn I2cBus) -> Result<(i16, i16), SensorError> {
    let mut b = [0u8; 4];
    bus.write_read(ADDR, &[REG_DATA | AUTO_INCREMENT], &mut b)?;
    Ok((
        i16::from_le_bytes([b[0], b[1]]),
        i16::from_le_bytes([b[2], b[3]]),
    ))
}

/// The two calibration points of each quantity: the value in its unit and
/// the raw output the chip gave at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    h0: f64,
    h1: f64,
    h0_out: f64,
    h1_out: f64,
    t0: f64,
    t1: f64,
    t0_out: f64,
    t1_out: f64,
}

impl Calibration {
    /// Decode registers 0x30 to 0x3F. A chip whose two points coincide
    /// (all zero, or a bus that returns garbage) would divide by zero.
    pub fn decode(b: &[u8; 16]) -> Result<Self, SensorError> {
        let word = |i: usize| f64::from(i16::from_le_bytes([b[i], b[i + 1]]));
        let t0 = u16::from(b[2]) | u16::from(b[5] & 0x03) << 8;
        let t1 = u16::from(b[3]) | u16::from(b[5] & 0x0C) << 6;
        let c = Self {
            h0: f64::from(b[0]) / 2.0,
            h1: f64::from(b[1]) / 2.0,
            h0_out: word(6),
            h1_out: word(10),
            t0: f64::from(t0) / 8.0,
            t1: f64::from(t1) / 8.0,
            t0_out: word(12),
            t1_out: word(14),
        };
        if c.h0_out == c.h1_out || c.t0_out == c.t1_out {
            return Err(SensorError::Invalid("HTS221 calibration is flat".into()));
        }
        Ok(c)
    }

    pub fn humidity(&self, raw: i16) -> f64 {
        self.h0 + (f64::from(raw) - self.h0_out) * (self.h1 - self.h0) / (self.h1_out - self.h0_out)
    }

    pub fn temperature(&self, raw: i16) -> f64 {
        self.t0 + (f64::from(raw) - self.t0_out) * (self.t1 - self.t0) / (self.t1_out - self.t0_out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Registers 0x30 to 0x3F: H0 20 %, H1 80 %, T0 10 °C, T1 40 °C,
    /// H0_T0_OUT -3000, H1_T0_OUT 9000, T0_OUT 300, T1_OUT 1500.
    const REGISTERS: [u8; 16] = [
        0x28, 0xA0, 0x50, 0x40, 0x00, 0x04, 0x48, 0xF4, 0x00, 0x00, 0x28, 0x23, 0x2C, 0x01, 0xDC,
        0x05,
    ];

    #[test]
    fn calibration_decodes_the_registers() -> Result<(), SensorError> {
        let c = Calibration::decode(&REGISTERS)?;
        assert!((c.humidity(3000) - 50.0).abs() < 1e-9);
        assert!((c.humidity(-3000) - 20.0).abs() < 1e-9);
        assert!((c.temperature(900) - 25.0).abs() < 1e-9);
        assert!((c.temperature(300) - 10.0).abs() < 1e-9);
        assert!((c.temperature(1500) - 40.0).abs() < 1e-9);
        Ok(())
    }

    #[test]
    fn rejects_a_flat_calibration() {
        let mut flat_humidity = REGISTERS;
        flat_humidity[10..12].copy_from_slice(&REGISTERS[6..8]);
        assert!(matches!(
            Calibration::decode(&flat_humidity),
            Err(SensorError::Invalid(_))
        ));
        let mut flat_temperature = REGISTERS;
        flat_temperature[14..16].copy_from_slice(&REGISTERS[12..14]);
        assert!(matches!(
            Calibration::decode(&flat_temperature),
            Err(SensorError::Invalid(_))
        ));
    }
}
