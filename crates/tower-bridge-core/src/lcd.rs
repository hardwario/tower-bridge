//! TOWER LCD Module behind the Bridge Module: a TCA9534A at 0x3C with two
//! buttons and an RGB LED, and an APDS-9960 at 0x39. The display sits on SPI,
//! which the Bridge Module does not connect.
//!
//! Expander pins (schematic rev 2.4): P0 backlight (1 = off), P1 right button,
//! P2 DISP_ON, P3 left button, P4 green, P5 red and P6 blue LED (active low),
//! P7 DISP_CS. The buttons read 1 while pressed. The expander's interrupt is
//! not connected, so the input register is polled.
//!
//! Nothing is written to the expander before the APDS-9960 at 0x39 has
//! answered too: a bare TCA9534A at 0x3C may be someone else's device (an OLED
//! display answers there).

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The module's TCA9534A (A0 = A1 = GND, A2 = VDD). The schematic's 0x38 is
/// out of date.
pub const EXPANDER: u8 = 0x3C;
/// The module's APDS-9960.
pub const APDS: u8 = 0x39;

/// Output with the LEDs off, the display off (P2) and the backlight (P0) and
/// display select (P7) high.
pub const OUT_IDLE: u8 = 0xF1;

/// Time between two polls of the buttons, counted from the end of the last.
pub const POLL: Duration = Duration::from_millis(100);

/// APDS-9960 ID register values: 0xAB on the part the module is fitted with;
/// 0xA8 and 0x9C are accepted too, as the HARDWARIO firmware does.
pub fn is_apds_id(id: u8) -> bool {
    matches!(id, 0xAB | 0xA8 | 0x9C)
}

/// The colours the LED can show: its three colour lines are on or off.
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
    pub const ALL: [LedColor; 8] = [
        LedColor::Off,
        LedColor::Red,
        LedColor::Green,
        LedColor::Blue,
        LedColor::Yellow,
        LedColor::Cyan,
        LedColor::Magenta,
        LedColor::White,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LedColor::Off => "off",
            LedColor::Red => "red",
            LedColor::Green => "green",
            LedColor::Blue => "blue",
            LedColor::Yellow => "yellow",
            LedColor::Cyan => "cyan",
            LedColor::Magenta => "magenta",
            LedColor::White => "white",
        }
    }

    /// The colour lines the colour pulls low (P4 green, P5 red, P6 blue):
    /// the output register is [`OUT_IDLE`] with these bits cleared.
    pub fn mask(self) -> u8 {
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

    /// Case-insensitive, surrounding blanks ignored.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// The LED as a user wants it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedState {
    pub color: LedColor,
    pub blink: bool,
}

/// A change of the LED; a field that is not named stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LedChange {
    pub color: Option<LedColor>,
    pub blink: Option<bool>,
}

/// What is wanted of the module, kept by the acquisition thread so that it
/// survives a rescan, a new connection and a restart after a panic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LcdWanted {
    pub led: LedState,
    /// An alert is active and not acknowledged: the LED blinks red.
    pub alert_signal: bool,
    /// Read the gestures and the proximity of the APDS-9960.
    pub gestures: bool,
}

/// A detected LCD Module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LcdInfo {
    /// I2C switch channel on the Bridge Module.
    pub channel: u8,
    pub address: u8,
    /// The LED as the user set it; `alert_signal` says it blinks red instead.
    pub led: LedState,
    pub alert_signal: bool,
    pub gestures: bool,
}

/// Where an input event comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Left,
    Right,
    Gesture,
    Proximity,
}

/// What happened at an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    Click,
    Hold,
    Up,
    Down,
    Left,
    Right,
    Near,
    Far,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct InputEvent {
    /// Unix time in milliseconds when it was noticed.
    pub ts: i64,
    pub channel: u8,
    pub input: Input,
    pub event: InputKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_pull_their_lines_low() {
        let output = |c: LedColor| OUT_IDLE & !c.mask();
        assert_eq!(output(LedColor::Off), 0xF1);
        assert_eq!(output(LedColor::Red), 0xD1);
        assert_eq!(output(LedColor::Green), 0xE1);
        assert_eq!(output(LedColor::Blue), 0xB1);
        assert_eq!(output(LedColor::Yellow), 0xC1);
        assert_eq!(output(LedColor::Cyan), 0xA1);
        assert_eq!(output(LedColor::Magenta), 0x91);
        assert_eq!(output(LedColor::White), 0x81);
    }

    #[test]
    fn info_serializes_in_snake_case() -> Result<(), serde_json::Error> {
        let info = LcdInfo {
            channel: 0,
            address: 0x3C,
            led: LedState {
                color: LedColor::Red,
                blink: false,
            },
            alert_signal: false,
            gestures: true,
        };
        assert_eq!(
            serde_json::to_string(&info)?,
            r#"{"channel":0,"address":60,"led":{"color":"red","blink":false},"alert_signal":false,"gestures":true}"#
        );
        assert_eq!(LedColor::parse("  Magenta "), Some(LedColor::Magenta));
        assert_eq!(LedColor::parse("pink"), None);
        Ok(())
    }
}
