//! Broadcom APDS-9960 on the TOWER LCD Module: ambient light here, gestures
//! and proximity in [`crate::lcd`]. The two share the chip, so the registers
//! are split: this driver owns PON and AEN in ENABLE, ATIME and the AGAIN field
//! of CONTROL; everything else is changed by read, modify and write only.

use super::SensorError;
use crate::bus::{BusError, I2cBus};

pub const ADDR: u8 = crate::lcd::APDS;

pub const REG_ENABLE: u8 = 0x80;
pub const REG_ATIME: u8 = 0x81;
pub const REG_CONTROL: u8 = 0x8F;
pub const REG_ID: u8 = 0x92;
pub const REG_STATUS: u8 = 0x93;

pub const ENABLE_PON: u8 = 0x01;
pub const ENABLE_AEN: u8 = 0x02;
const STATUS_AVALID: u8 = 0x01;

/// The ADC integrates 256 minus this many cycles of 2.78 ms (about 103 ms).
const ATIME: u8 = 0xDB;
const CYCLE_MS: f64 = 2.78;
/// AGAIN is the lowest two bits of CONTROL: 1x, 4x, 16x, 64x.
const AGAIN_MASK: u8 = 0b11;
const AGAIN_1X: u8 = 0;
const AGAIN_4X: u8 = 1;
/// A block from ENABLE through BDATA: 0x80 to 0x9B.
const BLOCK: usize = 28;
const CONTROL_AT: usize = (REG_CONTROL - REG_ENABLE) as usize;
const ATIME_AT: usize = (REG_ATIME - REG_ENABLE) as usize;
const ID_AT: usize = (REG_ID - REG_ENABLE) as usize;
const STATUS_AT: usize = (REG_STATUS - REG_ENABLE) as usize;
const DATA_AT: usize = 0x94 - REG_ENABLE as usize;

/// Lux per count per millisecond and unit of gain, applied to the weighted
/// colour sum. The datasheet gives no such figure: this is an estimate, to be
/// calibrated against an OPT3001 (see TODO.md).
const LUX_FACTOR: f64 = 52.0;

/// Back to 4x when a reading at 1x is below this share of the ADC's range:
/// at 4x it would still be far from saturating.
const LOW_SHARE: u32 = 8;

/// The ID register; [`crate::lcd::is_apds_id`] says whether it is an APDS-9960.
pub fn device_id(bus: &mut dyn I2cBus) -> Result<u8, BusError> {
    let mut id = [0u8];
    bus.write_read(ADDR, &[REG_ID], &mut id)?;
    Ok(id[0])
}

pub fn probe(bus: &mut dyn I2cBus) -> Result<bool, BusError> {
    device_id(bus).map(crate::lcd::is_apds_id)
}

/// Switch the ADC on, with a 103 ms integration and 4x gain. Bits the
/// gesture and proximity engine uses are kept.
pub fn init(bus: &mut dyn I2cBus) -> Result<(), BusError> {
    let mut enable = [0u8];
    bus.write_read(ADDR, &[REG_ENABLE], &mut enable)?;
    bus.write(ADDR, &[REG_ENABLE, enable[0] | ENABLE_PON | ENABLE_AEN])?;
    bus.write(ADDR, &[REG_ATIME, ATIME])?;
    set_gain(bus, AGAIN_4X)
}

fn set_gain(bus: &mut dyn I2cBus, again: u8) -> Result<(), BusError> {
    let mut control = [0u8];
    bus.write_read(ADDR, &[REG_CONTROL], &mut control)?;
    bus.write(ADDR, &[REG_CONTROL, (control[0] & !AGAIN_MASK) | again])
}

/// The ambient light in lux, or `None` while the sensor has no complete
/// integration yet, or when it saturated (the gain is lowered and the next
/// cycle measures again). An error means the part lost its set-up: another
/// chip, or power lost (PON or AEN cleared).
pub fn fetch(bus: &mut dyn I2cBus) -> Result<Option<f64>, SensorError> {
    let mut block = [0u8; BLOCK];
    bus.write_read(ADDR, &[REG_ENABLE], &mut block)?;
    if !crate::lcd::is_apds_id(block[ID_AT]) {
        return Err(SensorError::Invalid(format!(
            "APDS-9960 ID 0x{:02x}",
            block[ID_AT]
        )));
    }
    let on = ENABLE_PON | ENABLE_AEN;
    if block[0] & on != on {
        return Err(SensorError::Invalid("APDS-9960 is switched off".into()));
    }
    if block[STATUS_AT] & STATUS_AVALID == 0 {
        return Ok(None);
    }
    let word = |i: usize| u16::from_le_bytes([block[DATA_AT + 2 * i], block[DATA_AT + 2 * i + 1]]);
    let rgbc = [word(0), word(1), word(2), word(3)];
    let again = block[CONTROL_AT] & AGAIN_MASK;
    let cycles = 256 - u32::from(block[ATIME_AT]);
    let range = (1024 * cycles).min(u32::from(u16::MAX));
    // Any channel at its limit makes the colour sum meaningless.
    if rgbc.iter().any(|&c| u32::from(c) >= range) {
        if again != AGAIN_1X {
            set_gain(bus, AGAIN_1X)?;
        }
        return Ok(None);
    }
    let value = lux(rgbc, gain(again), f64::from(cycles) * CYCLE_MS);
    if again == AGAIN_1X && u32::from(rgbc[0]) < range / LOW_SHARE {
        set_gain(bus, AGAIN_4X)?;
    }
    Ok(Some(value))
}

/// The multiplier AGAIN stands for.
fn gain(again: u8) -> f64 {
    match again & AGAIN_MASK {
        0 => 1.0,
        1 => 4.0,
        2 => 16.0,
        _ => 64.0,
    }
}

/// Lux from the clear, red, green and blue counts, the gain and the
/// integration time in milliseconds.
pub fn lux(rgbc: [u16; 4], gain: f64, atime_ms: f64) -> f64 {
    let [_, r, g, b] = rgbc.map(f64::from);
    let y = -0.32466 * r + 1.57837 * g - 0.73191 * b;
    y.max(0.0) * LUX_FACTOR / (gain * atime_ms)
}

/// The counts a light of `lux` makes at the settings [`init`] writes: the
/// simulation's way back from [`lux`], for a lamp-like spectrum.
pub(crate) fn counts_for_lux(lux: f64) -> [u16; 4] {
    let atime_ms = (256.0 - f64::from(ATIME)) * CYCLE_MS;
    let y = lux.max(0.0) * gain(AGAIN_4X) * atime_ms / LUX_FACTOR;
    // Red 0.9 and blue 0.6 of the green count; clear is about their sum.
    let green = y / (-0.32466 * 0.9 + 1.57837 - 0.73191 * 0.6);
    let count = |c: f64| c.round().min(f64::from(u16::MAX)) as u16;
    [
        count(green * 2.5),
        count(green * 0.9),
        count(green),
        count(green * 0.6),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::mock::{LcdSim, MockBus, attach_lcd_module};
    use crate::climate::select_channel;

    fn bus_with_apds() -> Result<(MockBus, LcdSim), BusError> {
        let mut bus = MockBus::new();
        let sim = attach_lcd_module(&mut bus, 0);
        select_channel(&mut bus, 0)?;
        Ok((bus, sim))
    }

    fn register(bus: &mut MockBus, reg: u8) -> Result<u8, BusError> {
        let mut b = [0u8];
        bus.write_read(ADDR, &[reg], &mut b)?;
        Ok(b[0])
    }

    fn set_id(sim: &LcdSim, id: u8) {
        if let Ok(mut apds) = sim.apds.lock() {
            apds.id = id;
        }
    }

    fn set_light(sim: &LcdSim, rgbc: [u16; 4]) {
        if let Ok(mut apds) = sim.apds.lock() {
            apds.rgbc = rgbc;
        }
    }

    #[test]
    fn probe_accepts_ab_a8_9c() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_apds()?;
        for id in [0xAB, 0xA8, 0x9C] {
            set_id(&sim, id);
            assert!(probe(&mut bus)?, "0x{id:02x}");
        }
        set_id(&sim, 0x55);
        assert!(!probe(&mut bus)?);
        Ok(())
    }

    #[test]
    fn init_keeps_the_gesture_bits() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_apds()?;
        // PEN, WEN and GEN on, and the proximity gain and LED current set.
        bus.write(ADDR, &[REG_ENABLE, 0b0100_1100])?;
        bus.write(ADDR, &[REG_CONTROL, 0b1100_1000])?;
        init(&mut bus)?;
        assert_eq!(register(&mut bus, REG_ENABLE)?, 0b0100_1111);
        assert_eq!(register(&mut bus, REG_ATIME)?, 0xDB);
        assert_eq!(
            register(&mut bus, REG_CONTROL)?,
            0b1100_1001,
            "only AGAIN changes"
        );
        Ok(())
    }

    #[test]
    fn a_block_without_pon_or_with_another_id_fails() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_apds()?;
        for enable in [0x00, ENABLE_PON, ENABLE_AEN] {
            bus.write(ADDR, &[REG_ENABLE, enable])?;
            assert!(
                matches!(fetch(&mut bus), Err(SensorError::Invalid(_))),
                "ENABLE 0x{enable:02x}"
            );
        }
        init(&mut bus)?;
        assert!(fetch(&mut bus).is_ok());
        set_id(&sim, 0x44);
        assert!(matches!(fetch(&mut bus), Err(SensorError::Invalid(_))));
        Ok(())
    }

    #[test]
    fn no_value_while_avalid_is_clear() -> Result<(), SensorError> {
        let (mut bus, sim) = bus_with_apds()?;
        set_light(&sim, [2000, 500, 900, 300]);
        init(&mut bus)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.avalid = false;
        }
        assert_eq!(fetch(&mut bus)?, None, "no integration yet is no error");
        if let Ok(mut apds) = sim.apds.lock() {
            apds.avalid = true;
        }
        assert!(fetch(&mut bus)?.is_some());
        Ok(())
    }

    #[test]
    fn lux_from_rgbc() {
        // 4x gain, 37 cycles of 2.78 ms.
        let atime_ms = 37.0 * 2.78;
        let y = -0.32466 * 200.0 + 1.57837 * 300.0 - 0.73191 * 100.0;
        let expected = y * LUX_FACTOR / (4.0 * atime_ms);
        assert!((lux([1000, 200, 300, 100], 4.0, atime_ms) - expected).abs() < 1e-9);
        // Twice the gain halves the lux for the same counts.
        assert!(
            (lux([1000, 200, 300, 100], 8.0, atime_ms) * 2.0
                - lux([1000, 200, 300, 100], 4.0, atime_ms))
            .abs()
                < 1e-9
        );
        // Mostly blue light weighs negative: no light, not a negative one.
        assert_eq!(lux([500, 10, 20, 400], 4.0, atime_ms), 0.0);
    }

    #[test]
    fn saturation_switches_to_1x_without_a_value() -> Result<(), SensorError> {
        let (mut bus, sim) = bus_with_apds()?;
        init(&mut bus)?;
        assert_eq!(register(&mut bus, REG_CONTROL)? & AGAIN_MASK, AGAIN_4X);
        // 37 cycles integrate up to 37888 counts.
        set_light(&sim, [40_000, 20_000, 38_000, 9_000]);
        assert_eq!(fetch(&mut bus)?, None);
        assert_eq!(register(&mut bus, REG_CONTROL)? & AGAIN_MASK, AGAIN_1X);
        // At 1x the same light gives a value, and stays at 1x.
        set_light(&sim, [20_000, 6_000, 14_000, 5_000]);
        assert!(fetch(&mut bus)?.is_some());
        assert_eq!(register(&mut bus, REG_CONTROL)? & AGAIN_MASK, AGAIN_1X);
        // A low value at 1x brings 4x back, with the value of this cycle.
        set_light(&sim, [800, 200, 300, 100]);
        assert!(fetch(&mut bus)?.is_some());
        assert_eq!(register(&mut bus, REG_CONTROL)? & AGAIN_MASK, AGAIN_4X);
        Ok(())
    }
}
