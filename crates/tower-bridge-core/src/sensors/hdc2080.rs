//! Texas Instruments HDC2080 temperature and humidity sensor (TOWER Humidity Tag R2).
//!
//! The driver follows the datasheet (SNAS678C), not twr-sdk: it starts a
//! one-shot measurement of both quantities at 14 bit and reads the result
//! after it is flagged ready, without the automatic mode, the heater or
//! the alert pin.

use std::time::Duration;

use super::SensorError;
use crate::bus::{BusError, I2cBus};

/// Default address (ADDR to GND).
pub const ADDR: u8 = 0x40;
/// Address with ADDR to VDD, the tag's alternative.
pub const ALT_ADDR: u8 = 0x41;
/// Temperature LSB, MSB, humidity LSB, MSB: registers 0x00 to 0x03.
pub const REG_DATA: u8 = 0x00;
/// Bit 7 is DRDY_STATUS; reading the register clears it.
pub const REG_STATUS: u8 = 0x04;
/// Bit 7 is SOFT_RES.
pub const REG_RESET: u8 = 0x0E;
/// Measurement configuration and trigger.
pub const REG_MEASUREMENT: u8 = 0x0F;
/// Manufacturer ID, low byte first.
pub const REG_MANUFACTURER_ID: u8 = 0xFC;
/// "TI" as the two registers read little endian.
pub const MANUFACTURER_ID: u16 = 0x5449;
const SOFT_RESET: u8 = 0x80;
const DATA_READY: u8 = 0x80;
/// 14 bit temperature and humidity (bits 7 to 4 zero), MEAS_CONF 00 (humidity
/// and temperature), MEAS_TRIG. twr-sdk writes 0x07, which selects the
/// reserved MEAS_CONF 11. The conversion takes 610 µs for the humidity and
/// 660 µs for the temperature, so the result is ready long before the
/// cycle's fast phase reads it.
const MEASURE: u8 = 0x01;
/// As twr-sdk; the datasheet gives only 3 ms after power-up, and a reset is
/// rare.
pub const RESET_TIME: Duration = Duration::from_millis(50);
/// Equation 2 of the datasheet: the offset is 40.5 °C plus 0.08 °C per volt
/// of the supply above 1.8 V (TEMPPSRR, typical), and all of it is
/// subtracted. The TOWER bus runs at 3.3 V, so -40.62 °C; twr-sdk still uses
/// the older offset of -40.
const TEMPERATURE_OFFSET: f64 = -(40.5 + 0.08 * (3.3 - 1.8));

/// The manufacturer ID register: [`MANUFACTURER_ID`] for an HDC2080. An
/// SHT20 acknowledges the read too, so only the value tells them apart.
pub fn manufacturer_id(bus: &mut dyn I2cBus, addr: u8) -> Result<u16, BusError> {
    let mut b = [0u8; 2];
    bus.write_read(addr, &[REG_MANUFACTURER_ID], &mut b)?;
    Ok(u16::from_le_bytes(b))
}

pub fn soft_reset(bus: &mut dyn I2cBus, addr: u8) -> Result<(), BusError> {
    bus.write(addr, &[REG_RESET, SOFT_RESET])
}

pub fn trigger(bus: &mut dyn I2cBus, addr: u8) -> Result<(), BusError> {
    bus.write(addr, &[REG_MEASUREMENT, MEASURE])
}

/// Whether the result is ready. Ask before [`fetch`]: reading the data
/// registers clears the flag too, and a tag that lost its power reads 0.
pub fn is_ready(bus: &mut dyn I2cBus, addr: u8) -> Result<bool, BusError> {
    let mut b = [0u8; 1];
    bus.write_read(addr, &[REG_STATUS], &mut b)?;
    Ok(b[0] & DATA_READY != 0)
}

/// Read the result of a triggered measurement: (°C, %RH). The register
/// pointer moves on by itself, so one transfer takes all four bytes.
pub fn fetch(bus: &mut dyn I2cBus, addr: u8) -> Result<(f64, f64), SensorError> {
    let mut b = [0u8; 4];
    bus.write_read(addr, &[REG_DATA], &mut b)?;
    Ok(decode(&b))
}

/// Decode `[T lsb, T msb, RH lsb, RH msb]`: (°C, %RH).
pub fn decode(b: &[u8; 4]) -> (f64, f64) {
    (
        temperature(u16::from_le_bytes([b[0], b[1]])),
        humidity(u16::from_le_bytes([b[2], b[3]])),
    )
}

pub fn temperature(raw: u16) -> f64 {
    f64::from(raw) / 65536.0 * 165.0 + TEMPERATURE_OFFSET
}

pub fn humidity(raw: u16) -> f64 {
    f64::from(raw) / 65536.0 * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperature_follows_the_datasheet_equation() {
        assert!((temperature(0x0000) - -40.62).abs() < 0.001);
        assert!((temperature(0x8000) - 41.88).abs() < 0.001);
    }

    #[test]
    fn humidity_is_a_fraction_of_the_full_scale() {
        assert!((humidity(0x8000) - 50.0).abs() < 0.001);
        assert!((humidity(0x0000) - 0.0).abs() < 0.001);
    }

    #[test]
    fn decode_reads_little_endian_temperature_then_humidity() {
        let (t, rh) = decode(&[0x00, 0x80, 0x00, 0x80]);
        assert!((t - 41.88).abs() < 0.001);
        assert!((rh - 50.0).abs() < 0.001);
    }
}
