use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::info;

use crate::bus::{BusError, I2cBus};
use crate::climate::select_channel;
use crate::relay::absent_on_nack;

/// Schematic rev 2.4 says 0x38; the module answers at 0x3C.
pub const EXPANDER: u8 = 0x3C;
pub const APDS: u8 = 0x39;
pub const APDS_ID_REG: u8 = 0x92;
pub const APDS_ID: u8 = 0xAB;

const REG_INPUT: u8 = 0x00;
const REG_OUTPUT: u8 = 0x01;
const REG_CONFIG: u8 = 0x03;
// The buttons on P1 and P3 stay inputs.
const CONFIG: u8 = 0x0A;
// P4 green, P5 red and P6 blue light when low; P0 backlight off, P2 DISP_ON low, P7 DISP_CS high.
const OUT_IDLE: u8 = 0xF1;
const BLINK_HALF: Duration = Duration::from_millis(500);
// twr-sdk reads the buttons with idle state 0: a pressed button reads 1.
const LEFT: u8 = 1 << 3;
const RIGHT: u8 = 1 << 1;
pub const POLL: Duration = Duration::from_millis(100);
const HOLD: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    LeftClick,
    LeftHold,
    RightClick,
    RightHold,
}

impl Trigger {
    pub fn names(self) -> (&'static str, &'static str) {
        match self {
            Trigger::LeftClick => ("left", "click"),
            Trigger::LeftHold => ("left", "hold"),
            Trigger::RightClick => ("right", "click"),
            Trigger::RightHold => ("right", "hold"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    None,
    RelayTrue,
    RelayFalse,
    RelayPulseTrue,
    RelayPulseFalse,
    AcknowledgeAlerts,
    Mark,
}

#[derive(Default)]
struct Button {
    since: Option<Duration>,
    done: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedColor {
    #[default]
    Off,
    Red,
    Green,
    Blue,
    Yellow,
    Cyan,
    Magenta,
    White,
}

impl LedColor {
    fn lines(self) -> u8 {
        const GREEN: u8 = 1 << 4;
        const RED: u8 = 1 << 5;
        const BLUE: u8 = 1 << 6;
        match self {
            LedColor::Off => 0,
            LedColor::Red => RED,
            LedColor::Green => GREEN,
            LedColor::Blue => BLUE,
            LedColor::Yellow => RED | GREEN,
            LedColor::Cyan => GREEN | BLUE,
            LedColor::Magenta => RED | BLUE,
            LedColor::White => RED | GREEN | BLUE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedState {
    pub color: LedColor,
    #[serde(default)]
    pub blink: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LcdInfo {
    pub channel: u8,
    pub address: u8,
    pub led: LedState,
    pub alert_signal: bool,
}

pub struct LcdModule {
    channel: u8,
    lit: bool,
    next: Option<Duration>,
    left: Button,
    right: Button,
    polled: bool,
    next_poll: Duration,
}

impl LcdModule {
    pub fn detect(bus: &mut dyn I2cBus, channels: &[u8]) -> Result<Option<Self>, BusError> {
        for &channel in channels {
            if absent_on_nack(select_channel(bus, channel))?.is_none() {
                continue;
            }
            let mut b = [0u8];
            if absent_on_nack(bus.write_read(EXPANDER, &[REG_CONFIG], &mut b))?.is_none() {
                continue;
            }
            // An OLED display answers at 0x3C too; the APDS-9960 next to the expander tells them apart.
            if absent_on_nack(bus.write_read(APDS, &[APDS_ID_REG], &mut b))?.is_none()
                || b[0] != APDS_ID
            {
                continue;
            }
            info!("LCD Module found on I2C channel {channel}");
            return Ok(Some(Self {
                channel,
                lit: false,
                next: None,
                left: Button::default(),
                right: Button::default(),
                polled: false,
                next_poll: Duration::ZERO,
            }));
        }
        Ok(None)
    }

    pub fn show(
        &mut self,
        bus: &mut dyn I2cBus,
        now: Duration,
        led: LedState,
    ) -> Result<(), BusError> {
        if !led.blink {
            self.lit = true;
            self.next = None;
        } else if self.next.is_none_or(|t| now >= t) {
            self.lit = self.next.is_none() || !self.lit;
            self.next = Some(now + BLINK_HALF);
        }
        let out = if self.lit {
            OUT_IDLE & !led.color.lines()
        } else {
            OUT_IDLE
        };
        select_channel(bus, self.channel)?;
        bus.write(EXPANDER, &[REG_OUTPUT, out])?;
        bus.write(EXPANDER, &[REG_CONFIG, CONFIG])
    }

    pub fn next(&self) -> Duration {
        self.next.map_or(self.next_poll, |t| t.min(self.next_poll))
    }

    pub fn blink_due(&self, now: Duration) -> bool {
        self.next.is_some_and(|t| now >= t)
    }

    pub fn poll_due(&self, now: Duration) -> bool {
        now >= self.next_poll
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    pub fn poll(&mut self, bus: &mut dyn I2cBus, now: Duration) -> Result<Vec<Trigger>, BusError> {
        self.next_poll = now + POLL;
        select_channel(bus, self.channel)?;
        let mut input = [0u8];
        bus.write_read(EXPANDER, &[REG_INPUT], &mut input)?;
        let first = !self.polled;
        self.polled = true;
        let mut triggers = Vec::new();
        for (button, line, click, hold) in [
            (&mut self.left, LEFT, Trigger::LeftClick, Trigger::LeftHold),
            (
                &mut self.right,
                RIGHT,
                Trigger::RightClick,
                Trigger::RightHold,
            ),
        ] {
            let pressed = input[0] & line != 0;
            match button.since {
                None if pressed => {
                    button.since = Some(now);
                    button.done = first;
                }
                Some(_) if !pressed => {
                    if !button.done {
                        triggers.push(click);
                    }
                    *button = Button::default();
                }
                Some(since) if !button.done && now - since >= HOLD => {
                    button.done = true;
                    triggers.push(hold);
                }
                _ => {}
            }
        }
        Ok(triggers)
    }

    pub fn off(&self, bus: &mut dyn I2cBus) -> Result<(), BusError> {
        select_channel(bus, self.channel)?;
        bus.write(EXPANDER, &[REG_OUTPUT, OUT_IDLE])
    }

    pub fn info(&self, led: LedState, alert_signal: bool) -> LcdInfo {
        LcdInfo {
            channel: self.channel,
            address: EXPANDER,
            led,
            alert_signal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::mock::{MockBus, SimApds9960, SimTca9534a, Transaction};

    fn expander_writes(bus: &MockBus) -> Vec<Vec<u8>> {
        bus.log
            .iter()
            .filter_map(|t| match t {
                Transaction::Write(EXPANDER, data) => Some(data.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn needs_the_apds_next_to_the_expander() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(1, EXPANDER, Box::new(SimTca9534a::new()));
        assert!(LcdModule::detect(&mut bus, &[0, 1])?.is_none());
        bus.attach(1, APDS, Box::new(SimApds9960::default()));
        let lcd = LcdModule::detect(&mut bus, &[0, 1])?;
        assert_eq!(lcd.map(|l| l.channel), Some(1));
        assert!(expander_writes(&bus).is_empty());
        Ok(())
    }

    #[test]
    fn shows_the_color_and_blinks() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(0, EXPANDER, Box::new(SimTca9534a::new()));
        bus.attach(0, APDS, Box::new(SimApds9960::default()));
        let Some(mut lcd) = LcdModule::detect(&mut bus, &[0])? else {
            panic!("LCD Module not detected");
        };
        let red = LedState {
            color: LedColor::Red,
            blink: false,
        };
        lcd.show(&mut bus, Duration::ZERO, red)?;
        assert_eq!(
            expander_writes(&bus),
            [vec![REG_OUTPUT, 0xD1], vec![REG_CONFIG, CONFIG]]
        );

        let blink = LedState { blink: true, ..red };
        bus.log.clear();
        for ms in [0, 499, 500, 1000] {
            lcd.show(&mut bus, Duration::from_millis(ms), blink)?;
        }
        let outputs: Vec<u8> = expander_writes(&bus)
            .iter()
            .filter(|w| w[0] == REG_OUTPUT)
            .map(|w| w[1])
            .collect();
        assert_eq!(outputs, [0xD1, 0xD1, OUT_IDLE, 0xD1]);
        assert!(lcd.blink_due(Duration::from_millis(1500)));
        Ok(())
    }

    #[test]
    fn reports_clicks_and_holds() -> Result<(), BusError> {
        use Trigger::*;
        let mut bus = MockBus::new();
        bus.attach(0, EXPANDER, Box::new(SimTca9534a::new()));
        bus.attach(0, APDS, Box::new(SimApds9960::default()));
        let Some(mut lcd) = LcdModule::detect(&mut bus, &[0])? else {
            panic!("LCD Module not detected");
        };
        // The simulated inputs all read 1; the polarity register (0x02) flips the released buttons to 0.
        let mut reads = Vec::new();
        let mut at = |ms: u64, pressed: u8| -> Result<(), BusError> {
            bus.write(EXPANDER, &[0x02, !pressed])?;
            reads.push(lcd.poll(&mut bus, Duration::from_millis(ms))?);
            Ok(())
        };
        // Down when found, then released: nothing.
        at(0, LEFT)?;
        at(100, 0)?;
        // Click.
        at(200, LEFT)?;
        at(300, LEFT)?;
        at(400, 0)?;
        // Hold, reported once and no click on release.
        for ms in (500..=1600).step_by(100) {
            at(ms, RIGHT)?;
        }
        at(1700, 0)?;
        // A hold across a gap of a second.
        at(1800, LEFT)?;
        at(2800, LEFT)?;
        at(2900, 0)?;
        let triggers: Vec<(usize, Trigger)> = reads
            .iter()
            .enumerate()
            .flat_map(|(i, t)| t.iter().map(move |&t| (i, t)))
            .collect();
        assert_eq!(triggers, [(4, LeftClick), (15, RightHold), (19, LeftHold)]);
        Ok(())
    }
}
