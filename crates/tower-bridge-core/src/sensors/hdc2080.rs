//! Texas Instruments HDC2080 temperature and humidity sensor (Humidity Tag R2).

use super::SensorError;
use crate::bus::{BusError, I2cBus};

pub const ADDR: u8 = 0x40;
pub const ALT_ADDR: u8 = 0x41;
pub const REG_DATA: u8 = 0x00;
/// Write 0x01 to register 0x0F: measure temperature and humidity once, both
/// with 14-bit resolution.
pub const CMD_MEASURE: [u8; 2] = [0x0F, 0x01];

pub fn trigger(bus: &mut dyn I2cBus, addr: u8) -> Result<(), BusError> {
    bus.write(addr, &CMD_MEASURE)
}

pub fn fetch(bus: &mut dyn I2cBus, addr: u8) -> Result<(f64, f64), SensorError> {
    let mut b = [0u8; 4];
    bus.write_read(addr, &[REG_DATA], &mut b)?;
    Ok(decode(&b))
}

pub fn decode(b: &[u8; 4]) -> (f64, f64) {
    let t = f64::from(u16::from_le_bytes([b[0], b[1]]));
    let rh = f64::from(u16::from_le_bytes([b[2], b[3]]));
    // Temperature formula from the datasheet (SNAS678C, equation 2) with the
    // 3.3 V supply of the TOWER bus.
    let offset = 40.5 + 0.08 * (3.3 - 1.8);
    (t / 65536.0 * 165.0 - offset, rh / 65536.0 * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion() {
        let close = |(t, rh): (f64, f64), (et, erh): (f64, f64)| {
            assert!(
                (t - et).abs() < 0.001 && (rh - erh).abs() < 0.001,
                "{t} {rh}"
            );
        };
        close(decode(&[0, 0, 0, 0]), (-40.62, 0.0));
        close(decode(&[0x00, 0x80, 0x00, 0x80]), (41.88, 50.0));
    }
}
