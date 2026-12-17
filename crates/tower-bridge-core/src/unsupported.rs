use crate::bus::{BusError, I2cBus};
use crate::climate::select_channel;
use crate::model::ModuleKind;
use crate::relay::absent_on_nack;

/// Schematic rev 2.4 says 0x38; the module answers at 0x3C.
pub const LCD_EXPANDER: u8 = 0x3C;
pub const LCD_APDS: u8 = 0x39;
pub const APDS_ID_REG: u8 = 0x92;
pub const APDS_ID: u8 = 0xAB;
pub const SENSOR_EXPANDER: u8 = 0x3E;

const REG_CONFIG: u8 = 0x03;

// Address, register and the value it must read, if any.
type Part = (u8, u8, Option<u8>);

// A module counts when all its parts answer.
const MODULES: [(ModuleKind, &[Part]); 2] = [
    // An OLED display answers at 0x3C too; the APDS-9960 next to the expander tells them apart.
    (
        ModuleKind::LcdModule,
        &[
            (LCD_EXPANDER, REG_CONFIG, None),
            (LCD_APDS, APDS_ID_REG, Some(APDS_ID)),
        ],
    ),
    (
        ModuleKind::SensorModule,
        &[(SENSOR_EXPANDER, REG_CONFIG, None)],
    ),
];

fn answers(bus: &mut dyn I2cBus, (address, reg, value): Part) -> Result<bool, BusError> {
    let mut b = [0u8];
    let read = absent_on_nack(bus.write_read(address, &[reg], &mut b))?;
    Ok(read.is_some() && value.is_none_or(|v| b[0] == v))
}

/// The LCD Module and the Sensor Module on each channel, found by reads only.
pub fn detect(bus: &mut dyn I2cBus, channels: &[u8]) -> Result<Vec<(u8, ModuleKind)>, BusError> {
    let mut found = Vec::new();
    for &channel in channels {
        if absent_on_nack(select_channel(bus, channel))?.is_none() {
            continue;
        }
        for (module, parts) in MODULES {
            let mut all = true;
            for &part in parts {
                all = all && answers(bus, part)?;
            }
            if all {
                found.push((channel, module));
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::mock::{MockBus, SimApds9960, SimTca9534a, Transaction};

    #[test]
    fn finds_by_reads_only() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(1, LCD_EXPANDER, Box::new(SimTca9534a::new()));
        bus.attach(0, SENSOR_EXPANDER, Box::new(SimTca9534a::new()));
        assert_eq!(detect(&mut bus, &[0, 1])?, [(0, ModuleKind::SensorModule)]);
        bus.attach(1, LCD_APDS, Box::new(SimApds9960::default()));
        assert_eq!(
            detect(&mut bus, &[0, 1])?,
            [(0, ModuleKind::SensorModule), (1, ModuleKind::LcdModule)]
        );
        assert!(bus.log.iter().all(|t| match t {
            Transaction::Write(a, _) => ![LCD_EXPANDER, LCD_APDS, SENSOR_EXPANDER].contains(a),
            Transaction::WriteRead(_, w, _) => w.len() == 1,
            Transaction::Read(..) => true,
        }));
        Ok(())
    }
}
