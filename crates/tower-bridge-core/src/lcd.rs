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
use tracing::{debug, info, warn};

use crate::acquisition::PROBE_INTERVAL;
use crate::bus::{BusError, Clock, I2cBus};
use crate::climate::select_channel;

/// The module's TCA9534A (A0 = A1 = GND, A2 = VDD). The schematic's 0x38 is
/// out of date.
pub const EXPANDER: u8 = 0x3C;
/// The module's APDS-9960.
pub const APDS: u8 = 0x39;

const REG_INPUT: u8 = 0x00;
const REG_OUTPUT: u8 = 0x01;
const REG_CONFIG: u8 = 0x03;
const REG_APDS_ID: u8 = 0x92;

/// Output with the LEDs off, the display off (P2) and the backlight (P0) and
/// display select (P7) high.
pub const OUT_IDLE: u8 = 0xF1;
/// Direction register: the buttons (P1, P3) are inputs, everything else an
/// output.
const CONFIG: u8 = 0x0A;
/// The input pins; what the other pins read must be what was written.
const INPUT_PINS: u8 = 0x0A;

/// Time between two polls of the buttons, counted from the end of the last.
pub const POLL: Duration = Duration::from_millis(100);
/// How long a blinking LED stays lit, and how long dark.
const BLINK_HALF: Duration = Duration::from_millis(500);
/// How long a button is held down for a press to be a hold, not a click.
const HOLD: Duration = Duration::from_secs(1);
/// The buttons' pins, left and right.
const BUTTON_PINS: [(Input, u8); 2] = [(Input::Left, 0x08), (Input::Right, 0x02)];
/// APDS-9960 ENABLE bits of the proximity, wait and gesture engines. AEN
/// belongs to the light driver; PON is set here too, since the engines need
/// it and the light driver runs only in a measurement cycle (which a channel
/// without sensors never has).
const ENABLE_PEN: u8 = 0x04;
const ENABLE_WEN: u8 = 0x08;
const ENABLE_GEN: u8 = 0x40;
const GESTURE_ENGINES: u8 = ENABLE_PEN | ENABLE_WEN | ENABLE_GEN;
const GESTURE_NEEDS: u8 = GESTURE_ENGINES | crate::sensors::apds9960::ENABLE_PON;
/// What the gesture engine is configured with: WTIME about 50 ms, CONFIG1,
/// PPULSE, CONFIG2, CONFIG3, the entry and exit thresholds, GCONF1, GCONF2
/// (2x gain, 100 mA, 30.8 ms wait; 4x saturates on the LCD Module), the four
/// offsets, GPULSE and GCONF3. The engines are switched on after them.
const GESTURE_CONFIG: [(u8, u8); 15] = [
    (0x83, 0xEE),
    (0x8D, 0x60),
    (0x8E, 0x87),
    (0x90, 0x01),
    (0x9F, 0x00),
    (0xA0, 40),
    (0xA1, 30),
    (0xA2, 0x40),
    (0xA3, 0x26),
    (0xA4, 0),
    (0xA5, 0),
    (0xA7, 0),
    (0xA9, 0),
    (0xA6, 0xC9),
    (0xAA, 0x00),
];
/// GCONF4, from where GFLVL and GSTATUS follow within five bytes, and the
/// FIFO's address.
const REG_GCONF4: u8 = 0xAB;
const REG_GFIFO: u8 = 0xFC;
const GCONF4_GMODE: u8 = 0x01;
const GCONF4_GFIFO_CLR: u8 = 0x04;
/// A FIFO read is at most this long, and a multiple of a dataset's four bytes.
const FIFO_CHUNK: usize = crate::bus::ft260::MAX_CHUNK;
/// A gesture is judged by the datasets of its first two seconds.
const GESTURE_WINDOW: Duration = Duration::from_secs(2);
/// A hand over the sensor this long is near, not a gesture.
const NEAR_AFTER: Duration = Duration::from_secs(1);
/// A dataset counts when each of its four channels is over this.
const DATASET_MIN: u8 = 30;
/// A gesture needs the balance of one axis to move by more than this.
const GESTURE_MIN_CHANGE: i32 = 20;
/// How many quarter turns clockwise the module is turned from the chip's
/// own U, R, D, L: 0 means that what the chip calls up is up on the module.
/// To be set when tried on hardware.
const GESTURE_ORIENTATION: usize = 0;
/// Polls in a row that fail before the module counts as gone.
const LOST_AFTER: u8 = 3;
/// Disagreeing reads of the output pins in a row that mean a reset expander.
const RESET_AFTER: u8 = 2;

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

impl LedState {
    /// The state after `change`; a field the change does not name stays.
    pub fn with(self, change: LedChange) -> Self {
        Self {
            color: change.color.unwrap_or(self.color),
            blink: change.blink.unwrap_or(self.blink),
        }
    }
}

/// A change of the LED; a field that is not named stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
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

impl Input {
    pub fn as_str(self) -> &'static str {
        match self {
            Input::Left => "left",
            Input::Right => "right",
            Input::Gesture => "gesture",
            Input::Proximity => "proximity",
        }
    }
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

impl InputKind {
    pub fn as_str(self) -> &'static str {
        match self {
            InputKind::Click => "click",
            InputKind::Hold => "hold",
            InputKind::Up => "up",
            InputKind::Down => "down",
            InputKind::Left => "left",
            InputKind::Right => "right",
            InputKind::Near => "near",
            InputKind::Far => "far",
        }
    }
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

/// Non-fatal errors mean "not here"; transport failures propagate.
fn absent_on_nack<T>(r: Result<T, BusError>) -> Result<Option<T>, BusError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_fatal() => Err(e),
        Err(e) => {
            debug!("LCD Module probe: {e}");
            Ok(None)
        }
    }
}

/// What a poll last saw of a button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Button {
    /// Not read yet: a button already down is no press.
    #[default]
    Unknown,
    Up,
    /// Down at the first read: nothing is reported until it is let go.
    Stale,
    Down {
        since: Duration,
        hold_sent: bool,
    },
}

pub struct LcdModule {
    channel: u8,
    wanted: LcdWanted,
    /// What was last written to the output register.
    out: u8,
    /// The lit half of a blink; a blink starts lit.
    lit: bool,
    /// When a blinking LED changes its half; unset until the first poll
    /// after a change, which has the clock.
    half_ends: Option<Duration>,
    next_poll: Duration,
    failed_polls: u8,
    disagreeing_reads: u8,
    /// Left, right.
    buttons: [Button; 2],
    /// When ENABLE is to be read next, to see whether the gesture engine
    /// still runs; unset until the first poll after a change, which has the
    /// clock.
    gestures_checked: Option<Duration>,
    hand: Hand,
}

/// What the gesture engine last showed.
#[derive(Debug, Default)]
struct Hand {
    /// Since when a hand has been over the sensor (GMODE), as the polls saw.
    since: Option<Duration>,
    /// `near` was reported for this stay.
    near_sent: bool,
    /// The datasets read from the FIFO during this stay (U, D, L, R).
    datasets: Vec<[u8; 4]>,
    /// An idle engine is read every other poll; whether this one is.
    idle_turn: bool,
}

/// The direction on the module for one the chip sees, by
/// [`GESTURE_ORIENTATION`].
pub(crate) fn oriented(chip: InputKind) -> InputKind {
    const AROUND: [InputKind; 4] = [
        InputKind::Up,
        InputKind::Right,
        InputKind::Down,
        InputKind::Left,
    ];
    match AROUND.iter().position(|k| *k == chip) {
        Some(i) => AROUND[(i + GESTURE_ORIENTATION) % 4],
        None => chip,
    }
}

/// The gesture in the datasets of a stay: the balance between the two
/// photodiodes of each axis, in percent, from the first dataset to the last
/// where all four channels are over [`DATASET_MIN`]. The axis that moved
/// more, by more than [`GESTURE_MIN_CHANGE`], gives the direction. A hand
/// that crossed from the D side to the U side is up, from the L side to the
/// R side is right.
fn gesture_of(datasets: &[[u8; 4]]) -> Option<InputKind> {
    let strong = |d: &&[u8; 4]| d.iter().all(|&c| c > DATASET_MIN);
    let first = datasets.iter().find(strong)?;
    let last = datasets.iter().rev().find(strong)?;
    let balance = |d: &[u8; 4]| {
        let [u, dn, l, r] = d.map(i32::from);
        ((u - dn) * 100 / (u + dn), (l - r) * 100 / (l + r))
    };
    let (ud0, lr0) = balance(first);
    let (ud1, lr1) = balance(last);
    let (ud, lr) = (ud1 - ud0, lr1 - lr0);
    if ud.abs().max(lr.abs()) <= GESTURE_MIN_CHANGE {
        return None;
    }
    let chip = match (ud.abs() > lr.abs(), ud > 0, lr > 0) {
        (true, true, _) => InputKind::Up,
        (true, false, _) => InputKind::Down,
        (false, _, true) => InputKind::Left,
        (false, _, false) => InputKind::Right,
    };
    Some(oriented(chip))
}

impl LcdModule {
    /// Look for an LCD Module on the given switch channels and set it up.
    /// `Ok(None)` when nothing answers, or when the expander at 0x3C has no
    /// APDS-9960 beside it (then it is not an LCD Module and stays untouched).
    pub fn detect(
        bus: &mut dyn I2cBus,
        channels: &[u8],
        wanted: &LcdWanted,
    ) -> Result<Option<Self>, BusError> {
        for &channel in channels {
            if absent_on_nack(select_channel(bus, channel))?.is_none() {
                continue;
            }
            let mut config = [0u8];
            if absent_on_nack(bus.write_read(EXPANDER, &[REG_CONFIG], &mut config))?.is_none() {
                continue;
            }
            let mut id = [0u8];
            let apds = absent_on_nack(bus.write_read(APDS, &[REG_APDS_ID], &mut id))?;
            if !apds.is_some_and(|()| is_apds_id(id[0])) {
                debug!(
                    "0x{EXPANDER:02x} on I2C channel {channel} has no APDS-9960: not an LCD Module"
                );
                continue;
            }
            let mut module = Self {
                channel,
                wanted: *wanted,
                out: OUT_IDLE,
                lit: true,
                half_ends: None,
                next_poll: Duration::ZERO,
                failed_polls: 0,
                disagreeing_reads: 0,
                buttons: [Button::Unknown; 2],
                gestures_checked: None,
                hand: Hand::default(),
            };
            if absent_on_nack(module.init(bus))?.is_none() {
                continue;
            }
            info!("LCD Module found on I2C channel {channel}");
            return Ok(Some(module));
        }
        Ok(None)
    }

    pub fn info(&self) -> LcdInfo {
        LcdInfo {
            channel: self.channel,
            address: EXPANDER,
            led: self.wanted.led,
            alert_signal: self.wanted.alert_signal,
            gestures: self.wanted.gestures,
        }
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    /// When the next poll is due, on the acquisition clock.
    pub fn next_poll(&self) -> Duration {
        self.next_poll
    }

    /// The module stopped answering and is to be dropped.
    pub fn gone(&self) -> bool {
        self.failed_polls >= LOST_AFTER
    }

    /// The LED blinks, by the user's wish or because an alert is signalled.
    fn blinking(&self) -> bool {
        self.wanted.alert_signal || self.wanted.led.blink
    }

    /// The output register as it should be now: an alert signal shows red
    /// over the manual colour, and a blinking LED is dark in its dark half.
    fn wanted_output(&self) -> u8 {
        let color = if self.wanted.alert_signal {
            LedColor::Red
        } else {
            self.wanted.led.color
        };
        if self.blinking() && !self.lit {
            OUT_IDLE
        } else {
            OUT_IDLE & !color.mask()
        }
    }

    /// Outputs first, so that no pin changes level when it becomes an
    /// output, then the direction register. Also after a power loss of the
    /// module (the registers are back at their defaults).
    fn init(&mut self, bus: &mut dyn I2cBus) -> Result<(), BusError> {
        self.out = self.wanted_output();
        bus.write(EXPANDER, &[REG_OUTPUT, self.out])?;
        bus.write(EXPANDER, &[REG_CONFIG, CONFIG])?;
        if self.wanted.gestures {
            self.write_gestures(bus)?;
        }
        Ok(())
    }

    /// ENABLE as it is, for a change of the bits one driver owns.
    fn read_enable(bus: &mut dyn I2cBus) -> Result<u8, BusError> {
        let mut enable = [0u8];
        bus.write_read(APDS, &[crate::sensors::apds9960::REG_ENABLE], &mut enable)?;
        Ok(enable[0])
    }

    /// Configure the gesture engine and switch it on, the channel selected.
    fn write_gestures(&mut self, bus: &mut dyn I2cBus) -> Result<(), BusError> {
        for (reg, value) in GESTURE_CONFIG {
            bus.write(APDS, &[reg, value])?;
        }
        let enable = Self::read_enable(bus)?;
        bus.write(
            APDS,
            &[crate::sensors::apds9960::REG_ENABLE, enable | GESTURE_NEEDS],
        )?;
        // Datasets an earlier run left are no gestures of this one. GMODE is
        // written 0: nothing is forced.
        bus.write(APDS, &[REG_GCONF4, GCONF4_GFIFO_CLR])
    }

    /// Read the gestures and the proximity, or stop reading them. The wish
    /// is kept when the write fails; the check of ENABLE writes it again.
    /// Switching off with a hand reported `near` returns the `far` that its
    /// leaving would have brought, which nothing reads any more; it is
    /// returned also when the write fails, other than by a lost bridge.
    pub fn set_gestures(
        &mut self,
        bus: &mut dyn I2cBus,
        on: bool,
    ) -> Result<Vec<InputEvent>, BusError> {
        self.wanted.gestures = on;
        self.gestures_checked = None;
        let mut events = Vec::new();
        if !on && self.hand.near_sent {
            events.push(InputEvent {
                ts: crate::acquisition::unix_ms(),
                channel: self.channel,
                input: Input::Proximity,
                event: InputKind::Far,
            });
        }
        self.hand = Hand::default();
        let written = select_channel(bus, self.channel).and_then(|()| {
            if on {
                return self.write_gestures(bus);
            }
            let enable = Self::read_enable(bus)?;
            bus.write(
                APDS,
                &[
                    crate::sensors::apds9960::REG_ENABLE,
                    enable & !GESTURE_ENGINES,
                ],
            )
        });
        match written {
            Ok(()) => Ok(events),
            Err(e) if e.is_fatal() || events.is_empty() => Err(e),
            Err(e) => {
                warn!("LCD Module gestures: {e}");
                Ok(events)
            }
        }
    }

    /// Once in [`PROBE_INTERVAL`]: when the gesture engine is wanted but its
    /// bit is gone, the sensor lost power, and the configuration is written
    /// again. A refusal waits for the next check.
    fn keep_gestures(&mut self, bus: &mut dyn I2cBus, now: Duration) -> Result<(), BusError> {
        if !self.wanted.gestures {
            return Ok(());
        }
        let due = *self.gestures_checked.get_or_insert(now + PROBE_INTERVAL);
        if now < due {
            return Ok(());
        }
        self.gestures_checked = Some(now + PROBE_INTERVAL);
        let result = Self::read_enable(bus).and_then(|enable| {
            let runs = ENABLE_GEN | crate::sensors::apds9960::ENABLE_PON;
            if enable & runs != runs {
                warn!(
                    "LCD Module on channel {}: the gesture engine was off, setting it up again",
                    self.channel
                );
                self.write_gestures(bus)
            } else {
                Ok(())
            }
        });
        match result {
            Err(e) if e.is_fatal() => Err(e),
            _ => Ok(()),
        }
    }

    /// Write the output register when it is not what it should be. `out`
    /// follows only a write that went through, so a refused one is tried
    /// again at the next poll.
    fn write_output(&mut self, bus: &mut dyn I2cBus) -> Result<(), BusError> {
        let out = self.wanted_output();
        if out == self.out {
            return Ok(());
        }
        bus.write(EXPANDER, &[REG_OUTPUT, out])?;
        self.out = out;
        Ok(())
    }

    /// A blink starts in its lit half, whatever the half was.
    fn restart_blink(&mut self) {
        self.lit = true;
        self.half_ends = None;
    }

    /// Change the colour or the blinking. The change is kept even when the
    /// write fails: the next poll writes it again.
    pub fn set_led(&mut self, bus: &mut dyn I2cBus, change: LedChange) -> Result<(), BusError> {
        self.wanted.led = self.wanted.led.with(change);
        self.restart_blink();
        select_channel(bus, self.channel)?;
        self.write_output(bus)
    }

    /// Blink red while an alert is signalled, over whatever the user set.
    pub fn set_alert_signal(&mut self, bus: &mut dyn I2cBus, on: bool) -> Result<(), BusError> {
        // Nothing changes when the signal is as it was: no restart of a
        // running blink, and the bus is left alone.
        if self.wanted.alert_signal == on {
            return Ok(());
        }
        self.wanted.alert_signal = on;
        self.restart_blink();
        select_channel(bus, self.channel)?;
        self.write_output(bus)
    }

    /// Move a blinking LED on to its next half when its time has come.
    fn blink(&mut self, now: Duration) {
        if !self.blinking() {
            return;
        }
        let Some(ends) = self.half_ends else {
            self.half_ends = Some(now + BLINK_HALF);
            return;
        };
        if now >= ends {
            self.lit = !self.lit;
            let next = ends + BLINK_HALF;
            self.half_ends = Some(if next > now { next } else { now + BLINK_HALF });
        }
    }

    /// Read the buttons. The next poll is due [`POLL`] after this one ends,
    /// whatever happens, so a poll that cannot run is not asked for again at
    /// once.
    pub fn poll(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
    ) -> Result<Vec<InputEvent>, BusError> {
        let mut events = Vec::new();
        let result = self.read_inputs(bus).and_then(|pins| {
            let now = clock.now();
            if let Some(pins) = pins {
                events = self.press_events(pins, now);
            }
            self.blink(now);
            self.show(bus)?;
            self.keep_gestures(bus, now)?;
            events.extend(self.read_gestures(bus, now)?);
            Ok(())
        });
        self.next_poll = clock.now() + POLL;
        result.map(|()| events)
    }

    /// Read the gesture engine: every poll while a hand is over the sensor,
    /// else every other one. A failed read waits for the next poll.
    fn read_gestures(
        &mut self,
        bus: &mut dyn I2cBus,
        now: Duration,
    ) -> Result<Vec<InputEvent>, BusError> {
        if !self.wanted.gestures {
            return Ok(Vec::new());
        }
        if self.hand.since.is_none() {
            self.hand.idle_turn = !self.hand.idle_turn;
            if !self.hand.idle_turn {
                return Ok(Vec::new());
            }
        }
        match self.read_hand(bus, now) {
            Err(e) if e.is_fatal() => Err(e),
            Err(e) => {
                debug!("LCD Module gesture read: {e}");
                Ok(Vec::new())
            }
            Ok(events) => Ok(events),
        }
    }

    /// One look at the engine (the channel selected by the poll). A stay
    /// starts when GMODE is set or the FIFO holds datasets (a swipe that began
    /// and ended between two looks), and from then on the engine is looked at
    /// every poll. While datasets wait, one chunk of them is read per poll,
    /// whatever GMODE says, so a poll stays short; they are kept for
    /// [`GESTURE_WINDOW`] from the start of the stay and then thrown away.
    /// After `near` the FIFO is left alone. After a second of GMODE `near` is
    /// reported. The stay ends when GMODE is clear and the FIFO was empty at
    /// the look (after `near`: when GMODE is clear): `far` follows a `near`,
    /// else the datasets give the gesture, if any; then the FIFO is cleared.
    /// GMODE itself is never written back: writing 1 forces the engine into
    /// a gesture.
    fn read_hand(
        &mut self,
        bus: &mut dyn I2cBus,
        now: Duration,
    ) -> Result<Vec<InputEvent>, BusError> {
        let mut state = [0u8; 5];
        bus.write_read(APDS, &[REG_GCONF4], &mut state)?;
        let (gmode, level) = (state[0] & GCONF4_GMODE != 0, usize::from(state[3]));
        let mut events = Vec::new();
        let mut report = |input, event| {
            events.push(InputEvent {
                ts: crate::acquisition::unix_ms(),
                channel: self.channel,
                input,
                event,
            });
        };
        if self.hand.since.is_none() {
            if !gmode && level == 0 {
                return Ok(events);
            }
            self.hand.since = Some(now);
        }
        let elapsed = now.saturating_sub(self.hand.since.unwrap_or(now));
        if level > 0 && !self.hand.near_sent {
            let mut chunk = [0u8; FIFO_CHUNK];
            let n = (level * 4).min(FIFO_CHUNK);
            bus.write_read(APDS, &[REG_GFIFO], &mut chunk[..n])?;
            if elapsed < GESTURE_WINDOW {
                let (datasets, _) = chunk[..n].as_chunks::<4>();
                self.hand.datasets.extend_from_slice(datasets);
            }
        }
        if gmode {
            if !self.hand.near_sent && elapsed >= NEAR_AFTER {
                self.hand.near_sent = true;
                report(Input::Proximity, InputKind::Near);
            }
            return Ok(events);
        }
        if level > 0 && !self.hand.near_sent {
            // Datasets were read just now; the end comes with the look that
            // finds the FIFO empty.
            return Ok(events);
        }
        if self.hand.near_sent {
            report(Input::Proximity, InputKind::Far);
        } else if let Some(gesture) = gesture_of(&self.hand.datasets) {
            report(Input::Gesture, gesture);
        }
        self.hand = Hand {
            idle_turn: self.hand.idle_turn,
            ..Hand::default()
        };
        // A refused clear is of no use to retry: the next stay starts with
        // the datasets the FIFO then holds.
        match bus.write(APDS, &[REG_GCONF4, GCONF4_GFIFO_CLR]) {
            Err(e) if e.is_fatal() => Err(e),
            _ => Ok(events),
        }
    }

    /// A click is reported when the button is let go and no read saw it down
    /// for [`HOLD`], a hold once, when a read sees [`HOLD`] reached. Taps
    /// shorter than a poll go unseen.
    fn press_events(&mut self, pins: u8, now: Duration) -> Vec<InputEvent> {
        let mut events = Vec::new();
        let mut report = |input, event| {
            events.push(InputEvent {
                ts: crate::acquisition::unix_ms(),
                channel: self.channel,
                input,
                event,
            });
        };
        for (state, &(input, mask)) in self.buttons.iter_mut().zip(&BUTTON_PINS) {
            let down = pins & mask != 0;
            *state = match (*state, down) {
                (Button::Unknown | Button::Up | Button::Stale, false) => Button::Up,
                (Button::Unknown | Button::Stale, true) => Button::Stale,
                (Button::Up, true) => Button::Down {
                    since: now,
                    hold_sent: false,
                },
                (Button::Down { since, hold_sent }, true) => {
                    let hold = !hold_sent && now.saturating_sub(since) >= HOLD;
                    if hold {
                        report(input, InputKind::Hold);
                    }
                    Button::Down {
                        since,
                        hold_sent: hold_sent || hold,
                    }
                }
                // A hold needs a read that saw the button down for a second:
                // after a gap between polls (the search for modules) a press
                // let go is a click, as no read saw it last longer.
                (Button::Down { hold_sent, .. }, false) => {
                    if !hold_sent {
                        report(input, InputKind::Click);
                    }
                    Button::Up
                }
            };
        }
        events
    }

    /// Write a change of the blink's half, on the channel the read of the
    /// same poll selected. A refusal counts as a failed poll like a failed
    /// read; only a transport failure is the bridge's.
    fn show(&mut self, bus: &mut dyn I2cBus) -> Result<(), BusError> {
        if self.failed_polls > 0 || self.wanted_output() == self.out {
            return Ok(());
        }
        match self.write_output(bus) {
            Err(e) if e.is_fatal() => Err(e),
            Err(_) => {
                self.fail();
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    /// The input register, or `None` when this poll's read cannot be trusted.
    fn read_inputs(&mut self, bus: &mut dyn I2cBus) -> Result<Option<u8>, BusError> {
        let mut input = [0u8];
        let read = select_channel(bus, self.channel)
            .and_then(|()| bus.write_read(EXPANDER, &[REG_INPUT], &mut input));
        if let Err(e) = read {
            if e.is_fatal() {
                return Err(e);
            }
            self.fail();
            return Ok(None);
        }
        // The output pins must read what was written; anything else is a
        // garbled transfer, or a module that lost power.
        if (input[0] ^ self.out) & !INPUT_PINS != 0 {
            self.disagreeing_reads += 1;
            if self.disagreeing_reads >= RESET_AFTER {
                self.disagreeing_reads = 0;
                warn!(
                    "LCD Module on channel {} was reset, setting it up again",
                    self.channel
                );
                // A set-up counts against the module until a read agrees
                // again. A module that keeps reading wrong, or does not take
                // the set-up, is then dropped like one that stopped
                // answering, not set up five times a second for good; and
                // only a transport failure is the bridge's.
                let set_up = self.init(bus);
                self.fail();
                if let Err(e) = set_up
                    && e.is_fatal()
                {
                    return Err(e);
                }
            }
            return Ok(None);
        }
        self.failed_polls = 0;
        self.disagreeing_reads = 0;
        Ok(Some(input[0]))
    }

    /// Count a poll that failed, and say so when the module is given up.
    fn fail(&mut self) {
        self.failed_polls = self.failed_polls.saturating_add(1);
        if self.gone() {
            warn!("LCD Module on channel {} stopped answering", self.channel);
        }
    }

    /// Switch the LEDs off, as the program ends, and then the gesture engine
    /// (which would run on with its LED pulses). The LED comes first: a
    /// failure of the engine's part must not keep it lit.
    pub fn stop(&mut self, bus: &mut dyn I2cBus) -> Result<(), BusError> {
        select_channel(bus, self.channel)?;
        self.out = OUT_IDLE;
        let led = bus.write(EXPANDER, &[REG_OUTPUT, OUT_IDLE]);
        let engine = if self.wanted.gestures {
            Self::read_enable(bus).and_then(|enable| {
                bus.write(
                    APDS,
                    &[
                        crate::sensors::apds9960::REG_ENABLE,
                        enable & !GESTURE_ENGINES,
                    ],
                )
            })
        } else {
            Ok(())
        };
        led.and(engine)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::mock::{
        LcdSim, MockBus, MockClock, SimTca9534a, Transaction, attach_lcd_module,
    };
    use crate::model::DeviceInfo;

    fn bus_with_lcd(channel: usize) -> (MockBus, LcdSim) {
        let mut bus = MockBus::new();
        let sim = attach_lcd_module(&mut bus, channel);
        (bus, sim)
    }

    fn detected(bus: &mut MockBus) -> Result<LcdModule, BusError> {
        match LcdModule::detect(bus, &[0, 1], &LcdWanted::default())? {
            Some(m) => Ok(m),
            None => panic!("LCD Module not detected"),
        }
    }

    fn writes_to_expander(bus: &MockBus) -> Vec<Vec<u8>> {
        bus.log
            .iter()
            .filter_map(|t| match t {
                Transaction::Write(a, d) if *a == EXPANDER => Some(d.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn detects_the_lcd_module_by_expander_and_apds() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_lcd(1);
        let module = detected(&mut bus)?;
        assert_eq!(
            module.info(),
            LcdInfo {
                channel: 1,
                address: 0x3C,
                led: LedState::default(),
                alert_signal: false,
                gestures: false,
            }
        );
        let mut empty = MockBus::new();
        assert!(LcdModule::detect(&mut empty, &[0, 1], &LcdWanted::default())?.is_none());
        Ok(())
    }

    #[test]
    fn an_expander_at_0x3c_without_the_apds_is_not_an_lcd_module() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(0, EXPANDER, Box::new(SimTca9534a::new()));
        assert!(LcdModule::detect(&mut bus, &[0, 1], &LcdWanted::default())?.is_none());
        Ok(())
    }

    #[test]
    fn nothing_is_written_to_0x3c_before_both_checks_pass() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(0, EXPANDER, Box::new(SimTca9534a::new()));
        LcdModule::detect(&mut bus, &[0, 1], &LcdWanted::default())?;
        assert!(writes_to_expander(&bus).is_empty());

        let (mut bus, _sim) = bus_with_lcd(0);
        detected(&mut bus)?;
        let apds_check = bus.log.iter().position(
            |t| matches!(t, Transaction::WriteRead(a, w, _) if *a == APDS && w == &[REG_APDS_ID]),
        );
        let first_write = bus
            .log
            .iter()
            .position(|t| matches!(t, Transaction::Write(a, _) if *a == EXPANDER));
        assert!(apds_check < first_write, "{:?}", bus.log);
        assert!(apds_check.is_some() && first_write.is_some());
        Ok(())
    }

    #[test]
    fn init_writes_output_0xf1_then_config_0x0a() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        detected(&mut bus)?;
        assert_eq!(
            writes_to_expander(&bus),
            vec![vec![0x01, 0xF1], vec![0x03, 0x0A]]
        );
        let Ok(pins) = sim.expander.lock() else {
            panic!("pins poisoned");
        };
        assert_eq!((pins.output(), pins.config()), (0xF1, 0x0A));
        Ok(())
    }

    #[test]
    fn an_lcd_module_that_stops_answering_is_dropped_after_three_polls() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.poll(&mut bus, &clock)?;
        assert!(!module.gone());
        bus.detach_all(0);
        for _ in 0..2 {
            module.poll(&mut bus, &clock)?;
            assert!(!module.gone());
        }
        module.poll(&mut bus, &clock)?;
        assert!(module.gone());
        Ok(())
    }

    #[test]
    fn a_reset_expander_is_set_up_again() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        if let Ok(mut pins) = sim.expander.lock() {
            pins.power_cycle();
        }
        module.poll(&mut bus, &clock)?;
        assert_eq!(
            sim.expander.lock().map(|p| p.config()).ok(),
            Some(0xFF),
            "one odd read is ignored"
        );
        module.poll(&mut bus, &clock)?;
        let Ok(pins) = sim.expander.lock() else {
            panic!("pins poisoned");
        };
        assert_eq!((pins.output(), pins.config()), (0xF1, 0x0A));
        Ok(())
    }

    #[test]
    fn a_module_that_keeps_reading_wrong_is_dropped() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        // An output pin that never reads what was written (a damaged
        // module): every second poll sets the module up again.
        if let Ok(mut pins) = sim.expander.lock() {
            pins.garble = std::iter::repeat_n(0x10, 6).collect();
        }
        for _ in 0..5 {
            module.poll(&mut bus, &clock)?;
            assert!(!module.gone());
        }
        module.poll(&mut bus, &clock)?;
        assert!(module.gone(), "three set-ups without a good read between");
        Ok(())
    }

    #[test]
    fn a_good_read_after_a_set_up_clears_the_count() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        let garble = |n: usize| {
            if let Ok(mut pins) = sim.expander.lock() {
                pins.garble = std::iter::repeat_n(0x10, n).collect();
            }
        };
        // One set-up, then good reads, then two more set-ups: never three
        // in a row.
        garble(2);
        for _ in 0..3 {
            module.poll(&mut bus, &clock)?;
        }
        garble(4);
        for _ in 0..4 {
            module.poll(&mut bus, &clock)?;
        }
        assert!(!module.gone());
        Ok(())
    }

    /// A bus on which the expander refuses writes, as a module unplugged
    /// between a read and the set-up that follows it.
    struct RefusesWrites {
        inner: MockBus,
        refuse: bool,
    }

    impl I2cBus for RefusesWrites {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            if self.refuse && addr == EXPANDER {
                return Err(BusError::AddrNack);
            }
            self.inner.write(addr, data)
        }
        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.inner.read(addr, buf)
        }
        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.inner.write_read(addr, wr, rd)
        }
        fn recover(&mut self) -> Result<(), BusError> {
            self.inner.recover()
        }
        fn info(&self) -> &DeviceInfo {
            self.inner.info()
        }
    }

    #[test]
    fn a_set_up_that_is_refused_is_a_failed_poll_not_a_lost_bridge() -> Result<(), BusError> {
        let (inner, sim) = bus_with_lcd(0);
        let mut bus = RefusesWrites {
            inner,
            refuse: false,
        };
        let clock = MockClock::new();
        let mut module = match LcdModule::detect(&mut bus, &[0], &LcdWanted::default())? {
            Some(m) => m,
            None => panic!("LCD Module not detected"),
        };
        if let Ok(mut pins) = sim.expander.lock() {
            pins.garble = std::iter::repeat_n(0x10, 2).collect();
        }
        bus.refuse = true;
        module.poll(&mut bus, &clock)?;
        // An error here would be taken for a lost bridge by the acquisition.
        module.poll(&mut bus, &clock)?;
        assert!(!module.gone());
        Ok(())
    }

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
    fn stop_turns_the_leds_off() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        bus.write(EXPANDER, &[REG_OUTPUT, 0xD1])?;
        module.stop(&mut bus)?;
        assert_eq!(sim.expander.lock().map(|p| p.output()).ok(), Some(0xF1));
        Ok(())
    }

    #[test]
    fn stop_switches_the_gesture_engine_off() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        // Without gestures the sensor is not touched.
        let before = apds_writes(&sim).len();
        module.stop(&mut bus)?;
        assert_eq!(apds_writes(&sim).len(), before);

        set_apds_register(&mut bus, 0x80, 0x03)?;
        module.set_gestures(&mut bus, true)?;
        assert_eq!(apds_register(&sim, 0x80), 0x4F);
        bus.log.clear();
        module.stop(&mut bus)?;
        // PEN, WEN and GEN are off, the light measurement is not.
        assert_eq!(apds_register(&sim, 0x80), 0x03);
        // The LED goes first: a failure of the rest must not keep it lit.
        let led = bus
            .log
            .iter()
            .position(|t| matches!(t, Transaction::Write(a, _) if *a == EXPANDER));
        let engine = bus
            .log
            .iter()
            .position(|t| matches!(t, Transaction::Write(a, _) if *a == APDS));
        assert!(led.is_some() && led < engine, "{:?}", bus.log);
        Ok(())
    }

    #[test]
    fn switching_gestures_on_clears_the_fifo() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        module.set_gestures(&mut bus, true)?;
        // What an earlier run left in the FIFO.
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_over();
        }
        assert_eq!(apds_register(&sim, 0xAE), 32);
        module.set_gestures(&mut bus, true)?;
        assert_eq!(apds_register(&sim, 0xAE), 0);
        Ok(())
    }

    fn output(sim: &LcdSim) -> Option<u8> {
        sim.expander.lock().map(|p| p.output()).ok()
    }

    fn change(color: Option<LedColor>, blink: Option<bool>) -> LedChange {
        LedChange { color, blink }
    }

    #[test]
    fn setting_a_colour_writes_its_output() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        for colour in LedColor::ALL {
            module.set_led(&mut bus, change(Some(colour), None))?;
            assert_eq!(output(&sim), Some(OUT_IDLE & !colour.mask()), "{colour:?}");
        }
        assert_eq!(module.info().led.color, LedColor::White);
        Ok(())
    }

    #[test]
    fn blinking_toggles_every_500_ms() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.set_led(&mut bus, change(Some(LedColor::Red), Some(true)))?;
        assert_eq!(output(&sim), Some(0xD1), "a blink starts lit");
        module.poll(&mut bus, &clock)?;
        clock.sleep(Duration::from_millis(400));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xD1), "still lit before 500 ms");
        clock.sleep(Duration::from_millis(100));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xF1), "dark after 500 ms");
        clock.sleep(Duration::from_millis(500));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xD1), "lit again after 1 s");
        // A steady colour is never toggled.
        module.set_led(&mut bus, change(None, Some(false)))?;
        clock.sleep(Duration::from_secs(5));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xD1));
        Ok(())
    }

    #[test]
    fn a_poll_that_switches_the_blink_selects_the_channel_once() -> Result<(), BusError> {
        use crate::climate::SWITCH_ADDR;
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.set_led(&mut bus, change(Some(LedColor::Red), Some(true)))?;
        module.poll(&mut bus, &clock)?;
        clock.sleep(Duration::from_millis(500));
        bus.log.clear();
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xF1), "the poll switched the half");
        let selects = bus
            .log
            .iter()
            .filter(|t| matches!(t, Transaction::Write(a, _) if *a == SWITCH_ADDR))
            .count();
        assert_eq!(selects, 1, "{:?}", bus.log);
        Ok(())
    }

    #[test]
    fn the_alert_signal_blinks_red_over_the_manual_colour() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.set_led(&mut bus, change(Some(LedColor::Green), None))?;
        module.set_alert_signal(&mut bus, true)?;
        assert_eq!(output(&sim), Some(0xD1), "red, not green");
        module.poll(&mut bus, &clock)?;
        clock.sleep(Duration::from_millis(500));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xF1), "blinking");
        let info = module.info();
        assert_eq!(info.led.color, LedColor::Green, "the manual state is kept");
        assert!(info.alert_signal);
        Ok(())
    }

    #[test]
    fn repeating_the_signal_leaves_the_blink_alone() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.set_alert_signal(&mut bus, true)?;
        module.poll(&mut bus, &clock)?;
        clock.sleep(Duration::from_millis(500));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xF1), "in the dark half");
        // The same signal again, as often as the hub says it: no restart of
        // the blink to its lit half, and nothing on the bus.
        let transactions = bus.log.len();
        for _ in 0..3 {
            module.set_alert_signal(&mut bus, true)?;
        }
        assert_eq!(bus.log.len(), transactions);
        assert_eq!(output(&sim), Some(0xF1));
        clock.sleep(Duration::from_millis(400));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xF1), "the half runs its time out");
        clock.sleep(Duration::from_millis(100));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xD1));
        Ok(())
    }

    #[test]
    fn the_manual_colour_returns_after_the_signal() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.set_led(&mut bus, change(Some(LedColor::Green), None))?;
        module.set_alert_signal(&mut bus, true)?;
        // A colour chosen during the signal shows when the signal ends.
        module.set_led(&mut bus, change(Some(LedColor::Blue), None))?;
        assert_eq!(output(&sim), Some(0xD1));
        module.set_alert_signal(&mut bus, false)?;
        assert_eq!(output(&sim), Some(OUT_IDLE & !LedColor::Blue.mask()));
        module.poll(&mut bus, &clock)?;
        clock.sleep(Duration::from_secs(2));
        module.poll(&mut bus, &clock)?;
        assert_eq!(output(&sim), Some(0xB1), "no blinking left over");
        assert!(!module.info().alert_signal);
        Ok(())
    }

    #[test]
    fn a_change_keeps_the_fields_it_does_not_name() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        module.set_led(&mut bus, change(Some(LedColor::Red), Some(true)))?;
        module.set_led(&mut bus, change(None, Some(false)))?;
        assert_eq!(
            module.info().led,
            LedState {
                color: LedColor::Red,
                blink: false
            }
        );
        module.set_led(&mut bus, change(Some(LedColor::Cyan), None))?;
        assert_eq!(
            module.info().led,
            LedState {
                color: LedColor::Cyan,
                blink: false
            }
        );
        Ok(())
    }

    #[test]
    fn a_reset_expander_gets_its_colour_back() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.set_led(&mut bus, change(Some(LedColor::Red), None))?;
        if let Ok(mut pins) = sim.expander.lock() {
            pins.power_cycle();
        }
        module.poll(&mut bus, &clock)?;
        module.poll(&mut bus, &clock)?;
        let Ok(pins) = sim.expander.lock() else {
            panic!("pins poisoned");
        };
        assert_eq!((pins.output(), pins.config()), (0xD1, 0x0A));
        Ok(())
    }

    #[test]
    fn a_module_detected_with_a_wanted_colour_shows_it() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let wanted = LcdWanted {
            led: LedState {
                color: LedColor::Blue,
                blink: false,
            },
            ..LcdWanted::default()
        };
        assert!(LcdModule::detect(&mut bus, &[0], &wanted)?.is_some());
        assert_eq!(output(&sim), Some(0xB1));
        Ok(())
    }

    /// A bus on which every transfer takes 20 ms of the clock's time.
    struct SlowBus {
        inner: MockBus,
        clock: std::sync::Arc<MockClock>,
    }

    impl I2cBus for SlowBus {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            self.clock.sleep(Duration::from_millis(20));
            self.inner.write(addr, data)
        }
        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.clock.sleep(Duration::from_millis(20));
            self.inner.read(addr, buf)
        }
        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.clock.sleep(Duration::from_millis(20));
            self.inner.write_read(addr, wr, rd)
        }
        fn recover(&mut self) -> Result<(), BusError> {
            self.inner.recover()
        }
        fn info(&self) -> &DeviceInfo {
            self.inner.info()
        }
    }

    #[test]
    fn the_next_poll_counts_from_the_end_of_the_last() -> Result<(), BusError> {
        let (inner, _sim) = bus_with_lcd(0);
        let clock = std::sync::Arc::new(MockClock::new());
        let mut bus = SlowBus {
            inner,
            clock: clock.clone(),
        };
        let mut module = match LcdModule::detect(&mut bus, &[0], &LcdWanted::default())? {
            Some(m) => m,
            None => panic!("LCD Module not detected"),
        };
        let start = clock.now();
        module.poll(&mut bus, clock.as_ref())?;
        // The channel select and the read took 40 ms.
        assert_eq!(module.next_poll(), start + Duration::from_millis(40) + POLL);
        Ok(())
    }

    #[test]
    fn a_poll_that_cannot_run_still_moves_the_next_one_on() -> Result<(), BusError> {
        let (mut bus, _sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        clock.sleep(Duration::from_secs(5));
        let mut module = detected(&mut bus)?;
        bus.detach_all(0);
        module.poll(&mut bus, &clock)?;
        assert_eq!(module.next_poll(), clock.now() + POLL);
        Ok(())
    }

    fn press(sim: &LcdSim, left: bool, right: bool) {
        if let Ok(mut pins) = sim.expander.lock() {
            pins.left = left;
            pins.right = right;
        }
    }

    /// One poll after `wait`, reduced to who did what.
    fn poll_after(
        module: &mut LcdModule,
        bus: &mut MockBus,
        clock: &MockClock,
        wait: u64,
    ) -> Result<Vec<(Input, InputKind)>, BusError> {
        clock.sleep(Duration::from_millis(wait));
        let events = module.poll(bus, clock)?;
        Ok(events.iter().map(|e| (e.input, e.event)).collect())
    }

    #[test]
    fn a_press_released_within_a_second_is_a_click() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(1);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        assert!(poll_after(&mut module, &mut bus, &clock, 0)?.is_empty());
        press(&sim, true, false);
        assert!(poll_after(&mut module, &mut bus, &clock, 100)?.is_empty());
        assert!(poll_after(&mut module, &mut bus, &clock, 300)?.is_empty());
        press(&sim, false, false);
        clock.sleep(Duration::from_millis(100));
        let events = module.poll(&mut bus, &clock)?;
        assert_eq!(events.len(), 1);
        assert_eq!(
            (events[0].channel, events[0].input, events[0].event),
            (1, Input::Left, InputKind::Click)
        );
        assert!(events[0].ts > 0);
        Ok(())
    }

    #[test]
    fn a_press_held_for_a_second_is_one_hold_and_no_click() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        poll_after(&mut module, &mut bus, &clock, 0)?;
        press(&sim, true, false);
        assert!(poll_after(&mut module, &mut bus, &clock, 0)?.is_empty());
        assert!(poll_after(&mut module, &mut bus, &clock, 900)?.is_empty());
        assert_eq!(
            poll_after(&mut module, &mut bus, &clock, 100)?,
            vec![(Input::Left, InputKind::Hold)]
        );
        assert!(poll_after(&mut module, &mut bus, &clock, 500)?.is_empty());
        press(&sim, false, false);
        assert!(poll_after(&mut module, &mut bus, &clock, 100)?.is_empty());
        Ok(())
    }

    #[test]
    fn a_press_released_after_a_gap_between_polls_is_a_click() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        poll_after(&mut module, &mut bus, &clock, 0)?;
        press(&sim, false, true);
        poll_after(&mut module, &mut bus, &clock, 0)?;
        // No poll ran for a second (the search for modules): no read saw the
        // button down for a second, so a hold is not claimed.
        press(&sim, false, false);
        assert_eq!(
            poll_after(&mut module, &mut bus, &clock, 1200)?,
            vec![(Input::Right, InputKind::Click)]
        );
        Ok(())
    }

    #[test]
    fn a_click_after_a_hold_is_still_reported() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        poll_after(&mut module, &mut bus, &clock, 0)?;
        press(&sim, true, false);
        poll_after(&mut module, &mut bus, &clock, 0)?;
        poll_after(&mut module, &mut bus, &clock, 1000)?;
        press(&sim, false, false);
        poll_after(&mut module, &mut bus, &clock, 100)?;
        press(&sim, true, false);
        poll_after(&mut module, &mut bus, &clock, 100)?;
        press(&sim, false, false);
        assert_eq!(
            poll_after(&mut module, &mut bus, &clock, 100)?,
            vec![(Input::Left, InputKind::Click)]
        );
        Ok(())
    }

    #[test]
    fn a_garbled_read_is_no_press() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        poll_after(&mut module, &mut bus, &clock, 0)?;
        // The read that shows the button also has an output pin wrong: it is
        // thrown away whole, so the button was never seen going down.
        press(&sim, true, false);
        if let Ok(mut pins) = sim.expander.lock() {
            pins.garble = [0x10].into();
        }
        assert!(poll_after(&mut module, &mut bus, &clock, 100)?.is_empty());
        press(&sim, false, false);
        assert!(poll_after(&mut module, &mut bus, &clock, 100)?.is_empty());
        Ok(())
    }

    #[test]
    fn buttons_are_independent() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        poll_after(&mut module, &mut bus, &clock, 0)?;
        press(&sim, true, false);
        poll_after(&mut module, &mut bus, &clock, 100)?;
        press(&sim, true, true);
        poll_after(&mut module, &mut bus, &clock, 100)?;
        press(&sim, false, true);
        assert_eq!(
            poll_after(&mut module, &mut bus, &clock, 100)?,
            vec![(Input::Left, InputKind::Click)]
        );
        press(&sim, false, false);
        assert_eq!(
            poll_after(&mut module, &mut bus, &clock, 100)?,
            vec![(Input::Right, InputKind::Click)]
        );
        Ok(())
    }

    #[test]
    fn a_button_held_at_detection_is_no_click() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        press(&sim, true, false);
        let mut module = detected(&mut bus)?;
        poll_after(&mut module, &mut bus, &clock, 0)?;
        // Held past a second: still nothing, and nothing when let go.
        assert!(poll_after(&mut module, &mut bus, &clock, 1500)?.is_empty());
        press(&sim, false, false);
        assert!(poll_after(&mut module, &mut bus, &clock, 100)?.is_empty());
        press(&sim, true, false);
        poll_after(&mut module, &mut bus, &clock, 100)?;
        press(&sim, false, false);
        assert_eq!(
            poll_after(&mut module, &mut bus, &clock, 100)?,
            vec![(Input::Left, InputKind::Click)]
        );
        Ok(())
    }

    fn apds_writes(sim: &LcdSim) -> Vec<(u8, Vec<u8>)> {
        match sim.apds.lock() {
            Ok(apds) => apds.writes.clone(),
            Err(_) => panic!("APDS poisoned"),
        }
    }

    fn apds_register(sim: &LcdSim, reg: u8) -> u8 {
        match sim.apds.lock() {
            Ok(apds) => apds.register(reg),
            Err(_) => panic!("APDS poisoned"),
        }
    }

    fn set_apds_register(bus: &mut MockBus, reg: u8, value: u8) -> Result<(), BusError> {
        select_channel(bus, 0)?;
        bus.write(APDS, &[reg, value])
    }

    #[test]
    fn gestures_on_writes_the_configuration() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        assert!(apds_writes(&sim).is_empty(), "off until asked");
        module.set_gestures(&mut bus, true)?;
        assert!(module.info().gestures);
        let one = |reg: u8, value: u8| (reg, vec![value]);
        assert_eq!(
            apds_writes(&sim),
            vec![
                one(0x83, 0xEE),
                one(0x8D, 0x60),
                one(0x8E, 0x87),
                one(0x90, 0x01),
                one(0x9F, 0x00),
                one(0xA0, 40),
                one(0xA1, 30),
                one(0xA2, 0x40),
                one(0xA3, 0x26),
                one(0xA4, 0),
                one(0xA5, 0),
                one(0xA7, 0),
                one(0xA9, 0),
                one(0xA6, 0xC9),
                one(0xAA, 0x00),
                // Last, so that nothing runs on half a configuration.
                one(0x80, 0x4D),
                // Datasets of an earlier run are not gestures.
                one(0xAB, 0x04),
            ]
        );
        Ok(())
    }

    #[test]
    fn gestures_switch_the_sensor_on_themselves() -> Result<(), BusError> {
        // No light measurement has run: nothing has set PON, which the
        // gesture engine needs. AEN stays with the light driver.
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        module.set_gestures(&mut bus, true)?;
        assert_eq!(apds_register(&sim, 0x80), 0x4D);
        // Switching off leaves PON for the light driver.
        module.set_gestures(&mut bus, false)?;
        assert_eq!(apds_register(&sim, 0x80), 0x01);
        Ok(())
    }

    #[test]
    fn gestures_off_clears_only_pen_gen_and_wen() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        set_apds_register(&mut bus, 0x80, 0x03)?;
        module.set_gestures(&mut bus, true)?;
        assert_eq!(apds_register(&sim, 0x80), 0x4F);
        let before = apds_writes(&sim).len();
        module.set_gestures(&mut bus, false)?;
        assert!(!module.info().gestures);
        assert_eq!(apds_register(&sim, 0x80), 0x03);
        assert_eq!(
            apds_writes(&sim)[before..],
            [(0x80, vec![0x03])],
            "nothing else is written"
        );
        Ok(())
    }

    #[test]
    fn the_light_bits_are_left_alone() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let mut module = detected(&mut bus)?;
        // The light driver's PON, AEN and 4x gain; the proximity gain and
        // LED current set by someone else.
        set_apds_register(&mut bus, 0x80, 0x03)?;
        set_apds_register(&mut bus, 0x8F, 0b1100_1001)?;
        let before = apds_writes(&sim).len();
        module.set_gestures(&mut bus, true)?;
        assert_eq!(apds_register(&sim, 0x80), 0x4F);
        assert_eq!(apds_register(&sim, 0x8F), 0b1100_1001);
        assert!(
            apds_writes(&sim)[before..]
                .iter()
                .all(|(reg, _)| !matches!(reg, 0x81 | 0x8F)),
            "ATIME and CONTROL are not written"
        );
        Ok(())
    }

    #[test]
    fn a_module_detected_with_gestures_wanted_switches_them_on() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let wanted = LcdWanted {
            gestures: true,
            ..LcdWanted::default()
        };
        assert!(LcdModule::detect(&mut bus, &[0], &wanted)?.is_some());
        assert_eq!(apds_register(&sim, 0x80) & 0x4C, 0x4C);
        Ok(())
    }

    #[test]
    fn a_lost_gesture_config_is_written_again() -> Result<(), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        module.set_gestures(&mut bus, true)?;
        module.poll(&mut bus, &clock)?;

        // A minute with the config in place: ENABLE is read, nothing written.
        let writes = apds_writes(&sim).len();
        clock.sleep(crate::acquisition::PROBE_INTERVAL);
        module.poll(&mut bus, &clock)?;
        assert_eq!(apds_writes(&sim).len(), writes);

        // The sensor loses power; the next check writes the config again.
        if let Ok(mut apds) = sim.apds.lock() {
            apds.power_cycle();
        }
        module.poll(&mut bus, &clock)?;
        assert_eq!(apds_register(&sim, 0x80) & 0x4C, 0, "not before its time");
        clock.sleep(crate::acquisition::PROBE_INTERVAL);
        module.poll(&mut bus, &clock)?;
        assert_eq!(apds_register(&sim, 0x80) & 0x4C, 0x4C);
        assert_eq!(apds_register(&sim, 0xA0), 40);

        // PON gone alone (GEN still set) is as good as lost: the engine
        // does not run without it.
        set_apds_register(&mut bus, 0x80, 0x4C)?;
        clock.sleep(crate::acquisition::PROBE_INTERVAL);
        module.poll(&mut bus, &clock)?;
        assert_eq!(apds_register(&sim, 0x80), 0x4D);
        Ok(())
    }

    fn module_with_gestures() -> Result<(MockBus, LcdSim, MockClock, LcdModule), BusError> {
        let (mut bus, sim) = bus_with_lcd(0);
        let clock = MockClock::new();
        let mut module = detected(&mut bus)?;
        // The light driver has switched the sensor on (PON and AEN).
        set_apds_register(&mut bus, 0x80, 0x03)?;
        module.set_gestures(&mut bus, true)?;
        Ok((bus, sim, clock, module))
    }

    fn apds_reads(bus: &MockBus, reg: u8) -> Vec<usize> {
        bus.log
            .iter()
            .filter_map(|t| match t {
                Transaction::WriteRead(a, w, n) if *a == APDS && w == &[reg] => Some(*n),
                _ => None,
            })
            .collect()
    }

    /// A hand crosses the sensor from `from` to `to` and leaves; the events
    /// of the polls on the way, 100 ms apart.
    fn swipe_events(
        from: crate::bus::mock::Photodiode,
        to: crate::bus::mock::Photodiode,
    ) -> Result<Vec<(Input, InputKind)>, BusError> {
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        let mut events = poll_after(&mut module, &mut bus, &clock, 100)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.swipe(from, to);
        }
        for _ in 0..3 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        assert!(events.is_empty(), "nothing while the hand is there");
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_away();
        }
        for _ in 0..2 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        Ok(events)
    }

    #[test]
    fn a_swipe_left_to_right_is_right() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{L, R};
        assert_eq!(
            swipe_events(L, R)?,
            vec![(Input::Gesture, oriented(InputKind::Right))]
        );
        Ok(())
    }

    #[test]
    fn a_swipe_right_to_left_is_left() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{L, R};
        assert_eq!(
            swipe_events(R, L)?,
            vec![(Input::Gesture, oriented(InputKind::Left))]
        );
        Ok(())
    }

    #[test]
    fn a_swipe_from_the_d_side_to_the_u_side_is_up() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{D, U};
        assert_eq!(
            swipe_events(D, U)?,
            vec![(Input::Gesture, oriented(InputKind::Up))]
        );
        Ok(())
    }

    #[test]
    fn a_swipe_from_the_u_side_to_the_d_side_is_down() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{D, U};
        assert_eq!(
            swipe_events(U, D)?,
            vec![(Input::Gesture, oriented(InputKind::Down))]
        );
        Ok(())
    }

    #[test]
    fn a_weak_swipe_is_nothing() -> Result<(), BusError> {
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        // The left-right balance moves from +10 to -10: a change of 20, which
        // is not over 20. A dataset with a dark channel counts for nothing.
        if let Ok(mut apds) = sim.apds.lock() {
            apds.push_dataset([20, 100, 100, 100]);
            for _ in 0..3 {
                apds.push_dataset([100, 100, 110, 90]);
            }
            for _ in 0..3 {
                apds.push_dataset([100, 100, 90, 110]);
            }
            apds.push_dataset([100, 100, 10, 10]);
        }
        let mut events = Vec::new();
        for _ in 0..3 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_away();
        }
        for _ in 0..2 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        assert!(events.is_empty(), "{events:?}");
        Ok(())
    }

    #[test]
    fn a_hand_held_for_a_second_is_near_then_far() -> Result<(), BusError> {
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_over();
        }
        let mut events = Vec::new();
        let mut at = Vec::new();
        for i in 0..20 {
            let e = poll_after(&mut module, &mut bus, &clock, 100)?;
            if !e.is_empty() {
                at.push(i);
            }
            events.extend(e);
        }
        assert_eq!(events, vec![(Input::Proximity, InputKind::Near)]);
        // Not before a second of the hand being seen (the first read of it is
        // the second or third poll: an idle engine is read every other one).
        assert!(at[0] >= 10, "near after about a second: poll {at:?}");
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_away();
        }
        let far = poll_after(&mut module, &mut bus, &clock, 100)?;
        assert_eq!(far, vec![(Input::Proximity, InputKind::Far)]);
        Ok(())
    }

    #[test]
    fn switching_gestures_off_after_near_reports_far() -> Result<(), BusError> {
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_over();
        }
        let mut events = Vec::new();
        for _ in 0..16 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        assert_eq!(events, vec![(Input::Proximity, InputKind::Near)]);

        // The hand is still there when the gestures are switched off: its
        // leaving would never be seen, so `far` is reported now.
        let far = module.set_gestures(&mut bus, false)?;
        assert_eq!(
            far.iter().map(|e| (e.input, e.event)).collect::<Vec<_>>(),
            vec![(Input::Proximity, InputKind::Far)]
        );
        assert_eq!(far[0].channel, 0);
        // Once: nothing more is owed, and nothing without a `near`.
        assert!(module.set_gestures(&mut bus, false)?.is_empty());
        module.set_gestures(&mut bus, true)?;
        assert!(module.set_gestures(&mut bus, false)?.is_empty());
        Ok(())
    }

    #[test]
    fn no_gesture_after_near() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{L, R};
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.swipe(L, R);
        }
        let mut events = Vec::new();
        for _ in 0..16 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_away();
        }
        events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        assert_eq!(
            events,
            vec![
                (Input::Proximity, InputKind::Near),
                (Input::Proximity, InputKind::Far)
            ]
        );
        Ok(())
    }

    #[test]
    fn the_fifo_is_read_in_60_byte_chunks() -> Result<(), BusError> {
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_over();
        }
        bus.log.clear();
        // The first poll is an idle engine's turn off, then one chunk a poll.
        for _ in 0..4 {
            poll_after(&mut module, &mut bus, &clock, 100)?;
        }
        assert_eq!(
            apds_reads(&bus, 0xFC),
            vec![60, 60, 8],
            "32 datasets of 4 bytes"
        );
        Ok(())
    }

    #[test]
    fn a_full_fifo_is_read_one_chunk_a_poll() -> Result<(), BusError> {
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.hand_over();
        }
        // The next poll is an idle engine's turn off.
        poll_after(&mut module, &mut bus, &clock, 100)?;
        let mut per_poll = Vec::new();
        for _ in 0..4 {
            bus.log.clear();
            poll_after(&mut module, &mut bus, &clock, 100)?;
            per_poll.push(apds_reads(&bus, 0xFC));
        }
        assert_eq!(
            per_poll,
            vec![vec![60], vec![60], vec![8], vec![]],
            "one read of the FIFO in a poll, the rest in the next"
        );
        Ok(())
    }

    #[test]
    fn a_swipe_that_ended_between_two_reads_is_still_reported() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{L, R};
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        // Over before the next look: GMODE is 0 again, the datasets wait.
        if let Ok(mut apds) = sim.apds.lock() {
            apds.swipe(L, R);
            apds.hand_away();
        }
        let mut events = Vec::new();
        for _ in 0..4 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        assert_eq!(events, vec![(Input::Gesture, oriented(InputKind::Right))]);
        assert_eq!(apds_register(&sim, 0xAE), 0, "the FIFO is empty");
        Ok(())
    }

    #[test]
    fn the_end_of_a_swipe_is_read_before_it_is_judged() -> Result<(), BusError> {
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        // The first half of a move from the left to the right, seen while
        // the hand is there ...
        if let Ok(mut apds) = sim.apds.lock() {
            for _ in 0..3 {
                apds.push_dataset([100, 100, 200, 40]);
            }
        }
        let mut events = Vec::new();
        for _ in 0..3 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        // ... and its end, which comes just before GMODE falls.
        if let Ok(mut apds) = sim.apds.lock() {
            for _ in 0..3 {
                apds.push_dataset([100, 100, 40, 200]);
            }
            apds.hand_away();
        }
        for _ in 0..3 {
            events.extend(poll_after(&mut module, &mut bus, &clock, 100)?);
        }
        assert_eq!(events, vec![(Input::Gesture, oriented(InputKind::Right))]);
        Ok(())
    }

    #[test]
    fn gmode_is_never_written_back() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{L, R};
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        for _ in 0..2 {
            poll_after(&mut module, &mut bus, &clock, 100)?;
            if let Ok(mut apds) = sim.apds.lock() {
                apds.swipe(L, R);
            }
            for _ in 0..4 {
                poll_after(&mut module, &mut bus, &clock, 100)?;
            }
            if let Ok(mut apds) = sim.apds.lock() {
                apds.hand_away();
            }
            for _ in 0..3 {
                poll_after(&mut module, &mut bus, &clock, 100)?;
            }
        }
        let gconf4: Vec<Vec<u8>> = apds_writes(&sim)
            .into_iter()
            .filter(|(reg, _)| *reg == 0xAB)
            .map(|(_, bytes)| bytes)
            .collect();
        assert!(!gconf4.is_empty());
        assert!(
            gconf4.iter().all(|b| b.iter().all(|v| v & 1 == 0)),
            "GMODE written as 1: {gconf4:?}"
        );
        Ok(())
    }

    #[test]
    fn the_fifo_is_cleared_after_a_gesture() -> Result<(), BusError> {
        use crate::bus::mock::Photodiode::{L, R};
        let (mut bus, sim, clock, mut module) = module_with_gestures()?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        if let Ok(mut apds) = sim.apds.lock() {
            apds.swipe(L, R);
        }
        for _ in 0..3 {
            poll_after(&mut module, &mut bus, &clock, 100)?;
        }
        // Datasets the read did not take stay until the clear.
        if let Ok(mut apds) = sim.apds.lock() {
            apds.push_dataset([100; 4]);
            apds.hand_away();
        }
        // The first poll reads them, the next sees the FIFO empty.
        poll_after(&mut module, &mut bus, &clock, 100)?;
        poll_after(&mut module, &mut bus, &clock, 100)?;
        assert!(apds_writes(&sim).contains(&(0xAB, vec![0x04])));
        assert_eq!(apds_register(&sim, 0xAE), 0, "GFLVL");
        Ok(())
    }

    #[test]
    fn an_idle_engine_is_read_every_second_poll() -> Result<(), BusError> {
        let (mut bus, _sim, clock, mut module) = module_with_gestures()?;
        bus.log.clear();
        for _ in 0..6 {
            poll_after(&mut module, &mut bus, &clock, 100)?;
        }
        assert_eq!(apds_reads(&bus, 0xAB), vec![5, 5, 5]);

        module.set_gestures(&mut bus, false)?;
        bus.log.clear();
        for _ in 0..6 {
            poll_after(&mut module, &mut bus, &clock, 100)?;
        }
        assert!(apds_reads(&bus, 0xAB).is_empty(), "off: no reads");
        Ok(())
    }

    #[test]
    fn input_names_are_the_serialized_ones() -> Result<(), serde_json::Error> {
        for input in [Input::Left, Input::Right, Input::Gesture, Input::Proximity] {
            assert_eq!(
                serde_json::to_string(&input)?,
                format!("\"{}\"", input.as_str())
            );
        }
        for kind in [
            InputKind::Click,
            InputKind::Hold,
            InputKind::Up,
            InputKind::Down,
            InputKind::Left,
            InputKind::Right,
            InputKind::Near,
            InputKind::Far,
        ] {
            assert_eq!(
                serde_json::to_string(&kind)?,
                format!("\"{}\"", kind.as_str())
            );
        }
        Ok(())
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
