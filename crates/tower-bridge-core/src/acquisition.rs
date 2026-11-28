//! Background acquisition thread: owns the bridge, reconnects when it goes
//! away, and measures on wall-clock aligned ticks.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use serde::Serialize;
use tracing::{debug, error, info, warn};

use crate::bus::discovery::{BackendPref, Discovery, OpenError};
use crate::bus::{BusError, Clock, I2cBus, SystemClock};
use crate::climate::select_channel;
use crate::climate::{ChannelMode, ClimateR1, Sensors};
use crate::gps::{GpsInfo, GpsModule};
use crate::model::{DeviceInfo, DeviceState, Reading, SensorSource};
use crate::nfc::{NfcError, NfcInfo, NfcTag};
use crate::relay::{MAX_PULSE, MIN_PULSE, RelayInfo, RelayModule};
use crate::sensor_module::{Check, IoChange, Revision, SensorModule, SensorModuleInfo};

pub const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);
pub const NO_MODULE_RETRY: Duration = Duration::from_secs(2);
pub const MIN_INTERVAL: Duration = Duration::from_secs(2);
const FAILED_CYCLES_REDETECT: u32 = 3;
const FAILED_CYCLES_REOPEN: u32 = 5;
/// How often to look for sensors and a Relay Module that were not found
/// (a tag may be plugged in while the app runs).
const PROBE_INTERVAL: Duration = Duration::from_secs(60);
/// Switch channels searched for a Relay Module.
const RELAY_CHANNELS: [u8; 2] = [0, 1];
/// A measurement cycle takes about a second; one is not started when a relay
/// pulse ends sooner than this, so the pulse ends on time.
const PULSE_GUARD: Duration = Duration::from_millis(1500);
/// Between two attempts to switch back at the end of a pulse.
const PULSE_RETRY: Duration = Duration::from_secs(1);
/// Attempts to switch back after a pulse whose return failed.
const PULSE_RETRIES: u8 = 5;
/// How often relay commands are checked while a measurement waits for its
/// sensors.
const IDLE_SLICE: Duration = Duration::from_millis(25);

/// Why a command could not be carried out.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, Serialize)]
#[serde(tag = "code", content = "message", rename_all = "snake_case")]
pub enum AcqError {
    #[error("TOWER Bridge is not connected")]
    NotConnected,
    #[error("Relay Module not found")]
    NoRelay,
    #[error("TOWER NFC Tag not found")]
    NoNfc,
    #[error("Sensor Module not found")]
    NoSensorModule,
    #[error("Sensor Module R1.0 cannot switch VDD")]
    NoVddSwitch,
    #[error("{0}")]
    Nfc(String),
    #[error("{0}")]
    Bus(String),
}

/// Result of looking for the sensors again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RescanOutcome {
    Found { sources: Vec<SensorSource> },
    NoModule,
}

/// Where a command reports its outcome.
pub type Reply<T> = Sender<Result<T, AcqError>>;

#[derive(Clone, Debug)]
pub enum AcqCommand {
    SetInterval(Duration),
    SetChannel(ChannelMode),
    /// How the Climate Module R1 parts are named on each channel.
    SetClimateR1([ClimateR1; 2]),
    /// Blink the bridge LED; replies when the blinking has finished.
    Identify(Option<Reply<()>>),
    /// Forget the detected sensors and look again right away; replies with
    /// the result.
    Rescan(Option<Reply<RescanOutcome>>),
    /// Switch the Relay Module to `true` or `false`; ends a
    /// running pulse. Replies with its new state.
    SetRelay(bool, Option<Reply<RelayInfo>>),
    /// Switch the relay to `state` for `duration`, then back. Without a
    /// state: the opposite of the current one (`false` when unknown), or the
    /// running pulse is extended. Replies once the relay has switched over.
    PulseRelay {
        state: Option<bool>,
        duration: Duration,
        reply: Option<Reply<RelayInfo>>,
    },
    /// Write a URL to the NFC Tag (between measurements); replies with what
    /// the tag holds afterwards.
    WriteNfcUrl(String, Option<Reply<NfcInfo>>),
    /// Switch outputs of the Sensor Module, at once like the relay; what
    /// the change leaves out stays, and an empty one only asks. Replies
    /// with its new state.
    SetIo(IoChange, Option<Reply<SensorModuleInfo>>),
    /// Read the Sensor Module's input C or not.
    SetReadInputC(bool),
    Shutdown,
}

impl AcqCommand {
    fn is_relay(&self) -> bool {
        matches!(
            self,
            AcqCommand::SetRelay(..) | AcqCommand::PulseRelay { .. }
        )
    }

    fn is_io(&self) -> bool {
        matches!(self, AcqCommand::SetIo(..))
    }

    fn take_relay_reply(&mut self) -> Option<Reply<RelayInfo>> {
        match self {
            AcqCommand::SetRelay(_, reply) | AcqCommand::PulseRelay { reply, .. } => reply.take(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum AcqEvent {
    Device(DeviceState),
    /// A completed measurement of one channel, or of one further sensor on
    /// it (`sensor` set; `altitude` is not filled in here). Everything
    /// measured in the same cycle shares the timestamp, and a channel's
    /// reading comes before those of its further sensors.
    Reading(Reading),
    /// Relay Module found, switched or gone (`None`).
    Relay(Option<RelayInfo>),
    /// NFC Tag found, written, its URL changed, or gone (`None`).
    Nfc(Option<NfcInfo>),
    /// GPS Module found, its position or fix changed, or gone (`None`).
    Gps(Option<GpsInfo>),
    /// Sensor Module found, its outputs or input C changed, or gone (`None`).
    Io(Option<SensorModuleInfo>),
}

#[derive(Clone, Debug)]
pub struct AcqConfig {
    pub interval: Duration,
    pub channel: ChannelMode,
    pub climate_r1: [ClimateR1; 2],
    /// Where sensors keep state between runs (the LP8 sensor state, the
    /// SGPC3 baseline); none keeps nothing.
    pub state_dir: Option<std::path::PathBuf>,
    /// Read the Sensor Module's input C: off by default, since the terminal
    /// is unconnected (and floats) unless the module was reworked for it.
    pub read_input_c: bool,
}

impl Default for AcqConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(10),
            channel: ChannelMode::Auto,
            climate_r1: [ClimateR1::Auto; 2],
            state_dir: None,
            read_input_c: false,
        }
    }
}

/// Opens a bridge (again after every disconnect) and counts the bridges.
pub trait Bridges: Send {
    fn open(&mut self) -> Result<Box<dyn I2cBus>, OpenError>;

    /// TOWER Bridge Modules plugged in, the open one included.
    fn count(&mut self) -> usize {
        1
    }
}

/// A closure that opens a bridge, with one bridge plugged in.
impl<F> Bridges for F
where
    F: FnMut() -> Result<Box<dyn I2cBus>, OpenError> + Send,
{
    fn open(&mut self) -> Result<Box<dyn I2cBus>, OpenError> {
        self()
    }
}

pub type Opener = Box<dyn Bridges>;

struct Hardware(Discovery);

impl Bridges for Hardware {
    fn open(&mut self) -> Result<Box<dyn I2cBus>, OpenError> {
        self.0.open_first()
    }

    fn count(&mut self) -> usize {
        self.0.count()
    }
}

/// Opener for real hardware.
pub fn hardware_opener(pref: BackendPref) -> Opener {
    Box::new(Hardware(Discovery::new(pref)))
}

/// Opener that yields a simulated bridge (development without hardware).
pub fn simulated_opener() -> Opener {
    Box::new(|| Ok(Box::new(crate::bus::mock::SimulatedBridge::new()) as Box<dyn I2cBus>))
}

pub struct Acquisition {
    tx: Sender<AcqCommand>,
    join: Option<JoinHandle<()>>,
}

impl Acquisition {
    pub fn spawn(
        config: AcqConfig,
        opener: Opener,
        clock: Box<dyn Clock>,
        events: Sender<AcqEvent>,
    ) -> std::io::Result<Self> {
        let (tx, rx) = unbounded();
        let join = std::thread::Builder::new()
            .name("acquisition".into())
            .spawn(move || supervise(config, opener, clock, rx, events))?;
        Ok(Self {
            tx,
            join: Some(join),
        })
    }

    /// Spawn against real hardware.
    pub fn spawn_hardware(
        config: AcqConfig,
        pref: BackendPref,
        events: Sender<AcqEvent>,
    ) -> std::io::Result<Self> {
        Self::spawn(
            config,
            hardware_opener(pref),
            Box::new(SystemClock::new()),
            events,
        )
    }

    pub fn sender(&self) -> Sender<AcqCommand> {
        self.tx.clone()
    }

    /// Stop the thread (turns the LED off and closes the device), waiting up to `timeout`.
    pub fn shutdown(mut self, timeout: Duration) {
        let _ = self.tx.send(AcqCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let deadline = Instant::now() + timeout;
            while !join.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if join.is_finished() {
                let _ = join.join();
            }
        }
    }
}

fn supervise(
    config: AcqConfig,
    mut opener: Opener,
    clock: Box<dyn Clock>,
    rx: Receiver<AcqCommand>,
    events: Sender<AcqEvent>,
) {
    let mut worker = Worker {
        config,
        clock: Arc::from(clock),
        rx,
        events,
        last_state: None,
        last_relay: None,
        last_nfc: None,
        last_gps: None,
        last_io: None,
        gps_rejected_until: [None; 2],
        pulse: None,
        deferred: VecDeque::new(),
        pending_rescan: Vec::new(),
    };
    loop {
        let r = catch_unwind(AssertUnwindSafe(|| worker.run(&mut opener)));
        match r {
            Ok(()) => break,
            Err(_) => {
                error!("acquisition thread panicked; restarting");
                worker.last_state = None;
                if worker.wait(RECONNECT_INTERVAL, None) == Flow::Shutdown {
                    break;
                }
            }
        }
    }
    info!("acquisition stopped");
}

#[derive(Debug, PartialEq, Eq)]
enum Flow {
    /// The wait ended normally.
    Elapsed,
    /// Measure immediately.
    Now,
    Shutdown,
    /// The bridge failed while serving a background job.
    Lost(BusError),
}

enum Exit {
    Shutdown,
    Lost(BusError),
}

/// A running timed relay pulse.
#[derive(Clone, Copy, Debug)]
struct PendingPulse {
    due: Instant,
    /// Unix ms of `due`, for reporting, and for the end after a sleep.
    until_ms: i64,
    back: bool,
    /// Failed attempts to switch back.
    retries: u8,
}

impl PendingPulse {
    /// Time left until the pulse ends. `Instant` stands still while the
    /// computer sleeps (on macOS and Linux), so a pulse running into a sleep
    /// would end that much late; the wall clock catches up at the wake.
    /// Whichever ends it first wins: a pulse never runs longer than asked.
    /// Another attempt to switch back, a second from now by either clock.
    fn retry(self) -> Self {
        Self {
            due: Instant::now() + PULSE_RETRY,
            until_ms: unix_ms() + PULSE_RETRY.as_millis() as i64,
            retries: self.retries + 1,
            ..self
        }
    }

    fn left(&self) -> Duration {
        let wall = u64::try_from(self.until_ms.saturating_sub(unix_ms())).unwrap_or(0);
        self.due
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(wall))
    }
}

/// What a wait on a connected bridge can act on.
struct Session<'a> {
    bus: &'a mut dyn I2cBus,
    sensors: &'a mut Sensors,
    relay: &'a mut Option<RelayModule>,
    nfc: &'a mut Option<NfcTag>,
    gps: &'a mut Option<GpsModule>,
    io: &'a mut Option<SensorModule>,
    /// Waiting for the next measurement tick (a new interval re-aligns it).
    ticking: bool,
}

struct Worker {
    config: AcqConfig,
    clock: Arc<dyn Clock>,
    rx: Receiver<AcqCommand>,
    events: Sender<AcqEvent>,
    last_state: Option<DeviceState>,
    last_relay: Option<RelayInfo>,
    last_nfc: Option<NfcInfo>,
    last_gps: Option<GpsInfo>,
    last_io: Option<SensorModuleInfo>,
    /// Per channel, the clock time until which no GPS Module is looked for
    /// there (something else answered at its expander address).
    gps_rejected_until: [Option<Duration>; 2],
    pulse: Option<PendingPulse>,
    /// Commands received during a measurement that wait for its end.
    deferred: VecDeque<AcqCommand>,
    pending_rescan: Vec<Reply<RescanOutcome>>,
}

impl Worker {
    fn resolve_rescan(&mut self, result: Result<RescanOutcome, AcqError>) {
        for reply in self.pending_rescan.drain(..) {
            let _ = reply.send(result.clone());
        }
    }

    fn emit_state(&mut self, state: DeviceState) {
        if self.last_state.as_ref() != Some(&state) {
            self.last_state = Some(state.clone());
            let _ = self.events.send(AcqEvent::Device(state));
        }
    }

    /// Report the sensors found (they changed, or someone asked).
    fn report_sensors(&mut self, device: &DeviceInfo, sensors: &Sensors) {
        let sources = sensors.sources();
        self.resolve_rescan(Ok(RescanOutcome::Found {
            sources: sources.clone(),
        }));
        let warnings = sensors.warnings();
        for w in &warnings {
            warn!(
                "I2C channel {}: {} at 0x{:02X} gives garbled data; another device answers \
                 at its address (move the tag to the other channel)",
                w.channel, w.sensor, w.address
            );
        }
        self.emit_state(DeviceState::Ready {
            device: device.clone(),
            sources,
            warnings,
        });
    }

    /// Count the bridges plugged in; a change is reported with the device.
    fn recount(&mut self, opener: &mut Opener, device: &mut DeviceInfo) {
        let n = u32::try_from(opener.count().max(1)).unwrap_or(u32::MAX);
        if n == device.bridges_connected {
            return;
        }
        if n > 1 {
            warn!(
                "{n} TOWER Bridge Modules are connected; only {} is read",
                device.path
            );
        }
        device.bridges_connected = n;
        if let Some(mut state) = self.last_state.clone()
            && let DeviceState::Ready { device: d, .. } | DeviceState::NoModule { device: d } =
                &mut state
        {
            d.clone_from(device);
            self.emit_state(state);
        }
    }

    fn emit_relay(&mut self, relay: Option<RelayInfo>) {
        if self.last_relay != relay {
            self.last_relay = relay;
            let _ = self.events.send(AcqEvent::Relay(relay));
        }
    }

    fn emit_nfc(&mut self, nfc: Option<NfcInfo>) {
        if self.last_nfc != nfc {
            match (&self.last_nfc, &nfc) {
                (None, Some(n)) => info!(
                    "TOWER NFC Tag ({}) found on I2C channel {}",
                    n.part, n.channel
                ),
                (Some(_), None) => info!("TOWER NFC Tag gone"),
                _ => {}
            }
            self.last_nfc = nfc.clone();
            let _ = self.events.send(AcqEvent::Nfc(nfc));
        }
    }

    fn emit_io(&mut self, io: Option<SensorModuleInfo>) {
        if self.last_io != io {
            self.last_io = io.clone();
            let _ = self.events.send(AcqEvent::Io(io));
        }
    }

    fn emit_gps(&mut self, gps: Option<GpsInfo>) {
        if self.last_gps != gps {
            if self.last_gps.is_none() != gps.is_none() {
                match &gps {
                    Some(g) => info!("TOWER GPS Module found on I2C channel {}", g.channel),
                    None => info!("TOWER GPS Module gone"),
                }
            }
            self.last_gps = gps.clone();
            let _ = self.events.send(AcqEvent::Gps(gps));
        }
    }

    /// Look for a GPS Module on either channel and power its receiver.
    fn probe_gps(
        &mut self,
        bus: &mut dyn I2cBus,
        gps: &mut Option<GpsModule>,
    ) -> Result<(), BusError> {
        if gps.is_some() {
            return Ok(());
        }
        let now = self.clock.now();
        for channel in RELAY_CHANNELS {
            if self.gps_rejected_until[usize::from(channel)].is_some_and(|t| now < t) {
                continue;
            }
            let found = select_channel(bus, channel).and_then(|()| GpsModule::probe(bus));
            match found {
                Ok(true) => {}
                Ok(false) => continue,
                Err(e) if e.is_fatal() => return Err(e),
                Err(_) => continue,
            }
            match GpsModule::start(bus, self.clock.as_ref(), channel) {
                Ok(module) => {
                    *gps = Some(module);
                    return Ok(());
                }
                Err(e) if e.is_fatal() => return Err(e),
                Err(_) => continue,
            }
        }
        Ok(())
    }

    /// Between measurements: TVOC every 30 s, the GPS position every 5 s,
    /// input C every 25 ms. Every job served moves its next time on, also
    /// when it fails; `Err` is a lost bridge.
    fn serve_background(&mut self, s: &mut Session<'_>) -> Result<(), BusError> {
        let clock = Arc::clone(&self.clock);
        // Only transport failures come back; sensor failures are counted.
        s.sensors.service(&mut *s.bus, clock.as_ref())?;
        self.poll_io(&mut *s.bus, s.io)?;
        let Some(module) = s.gps.as_mut() else {
            return Ok(());
        };
        if !module.due(clock.now()) {
            return Ok(());
        }
        let changed = match select_channel(&mut *s.bus, module.channel()) {
            Ok(()) => module.service(&mut *s.bus, clock.as_ref())?,
            Err(e) if e.is_fatal() => return Err(e),
            Err(_) => {
                module.missed(clock.now());
                false
            }
        };
        if module.gone() {
            let channel = module.channel();
            warn!("no GPS receiver answers on channel {channel}");
            let confirmed = module.confirmed();
            let _ = module.release(&mut *s.bus);
            *s.gps = None;
            // Not a GPS Module after all: leave that expander alone a while
            // (another channel may still have one). A module that answered
            // before was unplugged: look for it again with the next probe.
            if !confirmed {
                self.gps_rejected_until[usize::from(channel) % 2] =
                    Some(clock.now() + Duration::from_secs(600));
            }
            self.emit_gps(None);
        } else if changed || self.last_gps.is_none() {
            let info = module.info().cloned();
            if info.is_some() {
                self.emit_gps(info);
            }
        }
        Ok(())
    }

    /// Clock time of the next background job.
    fn background_due(s: &Session<'_>) -> Option<Duration> {
        let gps = s.gps.as_ref().map(GpsModule::next);
        let io = s.io.as_ref().and_then(SensorModule::next_poll);
        [s.sensors.next_service(), gps, io]
            .into_iter()
            .flatten()
            .min()
    }

    /// Look for the NFC Tag again; it also catches a URL a phone wrote.
    fn probe_nfc(
        &mut self,
        bus: &mut dyn I2cBus,
        nfc: &mut Option<NfcTag>,
    ) -> Result<(), BusError> {
        *nfc = NfcTag::detect(bus, &RELAY_CHANNELS)?;
        self.emit_nfc(nfc.as_ref().map(NfcTag::info));
        Ok(())
    }

    fn write_nfc(&mut self, s: &mut Session<'_>, url: &str) -> Result<NfcInfo, AcqError> {
        let tag = s.nfc.as_mut().ok_or(AcqError::NoNfc)?;
        let result = tag.write_url(&mut *s.bus, self.clock.as_ref(), url);
        let info = tag.info();
        self.emit_nfc(Some(info.clone()));
        match result {
            Ok(()) => {
                info!("TOWER NFC Tag URL written");
                Ok(info)
            }
            Err(NfcError::Bus(e)) => Err(AcqError::Bus(e.to_string())),
            Err(e) => Err(AcqError::Nfc(e.to_string())),
        }
    }

    fn relay_info(&self, relay: &RelayModule) -> RelayInfo {
        RelayInfo {
            pulse_until: self.pulse.map(|p| p.until_ms),
            ..relay.info()
        }
    }

    /// Look for a Relay Module (transport failures propagate).
    fn probe_relay(
        &mut self,
        bus: &mut dyn I2cBus,
        relay: &mut Option<RelayModule>,
    ) -> Result<(), BusError> {
        *relay = RelayModule::detect(bus, &RELAY_CHANNELS)?;
        self.pulse = None;
        let info = relay.as_ref().map(|r| self.relay_info(r));
        self.emit_relay(info);
        Ok(())
    }

    /// Switch the relay and report its state; a relay that stopped
    /// answering is forgotten.
    fn move_relay(
        &mut self,
        bus: &mut dyn I2cBus,
        relay: &mut Option<RelayModule>,
        state: bool,
    ) -> Result<RelayInfo, AcqError> {
        self.switch_relay(bus, relay, state)?;
        let info = relay
            .as_ref()
            .map(|r| self.relay_info(r))
            .ok_or(AcqError::NoRelay)?;
        self.emit_relay(Some(info));
        Ok(info)
    }

    /// One coil pulse; a relay that stopped answering is forgotten.
    fn switch_relay(
        &mut self,
        bus: &mut dyn I2cBus,
        relay: &mut Option<RelayModule>,
        state: bool,
    ) -> Result<(), AcqError> {
        let Some(module) = relay.as_mut() else {
            self.pulse = None;
            return Err(AcqError::NoRelay);
        };
        module.set(bus, self.clock.as_ref(), state).map_err(|e| {
            if e == BusError::AddrNack {
                *relay = None;
                self.pulse = None;
                self.emit_relay(None);
            }
            AcqError::Bus(e.to_string())
        })
    }

    fn start_pulse(
        &mut self,
        bus: &mut dyn I2cBus,
        relay: &mut Option<RelayModule>,
        state: Option<bool>,
        duration: Duration,
    ) -> Result<RelayInfo, AcqError> {
        let current = relay.as_ref().ok_or(AcqError::NoRelay)?.state();
        let running = self.pulse.map(|p| !p.back);
        let target = state
            .or(running)
            .unwrap_or_else(|| current.is_some_and(|c| !c));
        // Extending a pulse keeps where it returns to.
        let back = match self.pulse {
            Some(p) if running == Some(target) => p.back,
            _ => !target,
        };
        if !(running == Some(target) && current == Some(target)) {
            self.pulse = None;
            self.switch_relay(bus, relay, target)?;
        }
        // Timed from the moment the relay has switched (switching may first
        // wait for the coil capacitor to recharge).
        let duration = duration.clamp(MIN_PULSE, MAX_PULSE);
        self.pulse = Some(PendingPulse {
            due: Instant::now() + duration,
            until_ms: unix_ms() + duration.as_millis() as i64,
            back,
            retries: 0,
        });
        info!("relay pulse {target} for {} ms", duration.as_millis());
        let info = relay
            .as_ref()
            .map(|r| self.relay_info(r))
            .ok_or(AcqError::NoRelay)?;
        self.emit_relay(Some(info));
        Ok(info)
    }

    /// Switch back at the end of a pulse. A failed switch is tried again
    /// every second a few times: a latching relay would otherwise stay
    /// switched over for good.
    fn finish_pulse(&mut self, bus: &mut dyn I2cBus, relay: &mut Option<RelayModule>) {
        let Some(p) = self.pulse.take() else {
            return;
        };
        if let Err(e) = self.move_relay(bus, relay, p.back) {
            if relay.is_some() && p.retries < PULSE_RETRIES {
                warn!("relay pulse could not switch back, trying again: {e}");
                self.pulse = Some(p.retry());
            } else {
                warn!("relay pulse could not switch back: {e}");
                // No pulse any more: the state shown loses its end time.
                if let Some(info) = relay.as_ref().map(|r| self.relay_info(r)) {
                    self.emit_relay(Some(info));
                }
            }
        }
    }

    /// Look for a Sensor Module (transport failures propagate).
    fn probe_io(
        &mut self,
        bus: &mut dyn I2cBus,
        io: &mut Option<SensorModule>,
    ) -> Result<(), BusError> {
        *io = SensorModule::detect(bus, &RELAY_CHANNELS, self.config.read_input_c)?;
        if let Some(module) = io.as_mut() {
            // Input C once before the first report (it is due at once): a
            // bridge that cannot read it says so now, rather than being
            // reported readable until the first poll.
            module.poll_input(bus, self.clock.now())?;
        }
        self.emit_io(io.as_ref().map(SensorModule::info));
        Ok(())
    }

    /// Whether the Sensor Module is still there and configured. Only a
    /// transport failure ends the connection: any other error is about the
    /// bus (a failed switch select), and the next check tries again.
    fn check_io(
        &mut self,
        bus: &mut dyn I2cBus,
        io: &mut Option<SensorModule>,
    ) -> Result<(), BusError> {
        let Some(module) = io.as_mut() else {
            return Ok(());
        };
        match module.check(bus) {
            Ok(Check::Same) => {}
            Ok(Check::Reinitialised) => {
                let info = module.info();
                self.emit_io(Some(info));
            }
            Ok(Check::Gone) => {
                info!("Sensor Module gone");
                *io = None;
                self.emit_io(None);
            }
            Err(e) if e.is_fatal() => return Err(e),
            Err(e) => debug!("Sensor Module check: {e}"),
        }
        Ok(())
    }

    /// Switch outputs of the Sensor Module and report its state; a module
    /// that stopped answering is forgotten.
    fn set_io(
        &mut self,
        bus: &mut dyn I2cBus,
        io: &mut Option<SensorModule>,
        change: IoChange,
    ) -> Result<SensorModuleInfo, AcqError> {
        let module = io.as_mut().ok_or(AcqError::NoSensorModule)?;
        let info = module.info();
        // Refused whole: half a change would surprise more than none.
        if change.vdd.is_some() && info.revision == Revision::R1_0 {
            return Err(AcqError::NoVddSwitch);
        }
        if change.is_empty() {
            return Ok(info);
        }
        match module.set(bus, &change) {
            Ok(()) => {
                let info = module.info();
                self.emit_io(Some(info.clone()));
                Ok(info)
            }
            Err(e) => {
                if e == BusError::AddrNack {
                    info!("Sensor Module gone");
                    *io = None;
                    self.emit_io(None);
                }
                Err(AcqError::Bus(e.to_string()))
            }
        }
    }

    /// Read input C when due (a GPIO of the bridge, not an I2C transfer);
    /// `Err` is a lost bridge.
    fn poll_io(
        &mut self,
        bus: &mut dyn I2cBus,
        io: &mut Option<SensorModule>,
    ) -> Result<(), BusError> {
        let Some(module) = io.as_mut() else {
            return Ok(());
        };
        if module.poll_input(bus, self.clock.now())? {
            let info = module.info();
            self.emit_io(Some(info));
        }
        Ok(())
    }

    /// The last of the relay commands queued behind `cmd` (a relay command)
    /// takes its place. A burst of commands (a looping automation, many API
    /// calls at once) then switches the relay once rather than once per
    /// command, at 300 ms or more each, long after the callers gave up. The
    /// replies of the replaced commands come back to get the same answer.
    fn latest_relay_command(&mut self, mut cmd: AcqCommand) -> (AcqCommand, Vec<Reply<RelayInfo>>) {
        while let Ok(queued) = self.rx.try_recv() {
            self.deferred.push_back(queued);
        }
        let mut replaced = Vec::new();
        while let Some(i) = self.deferred.iter().position(AcqCommand::is_relay) {
            let Some(next) = self.deferred.remove(i) else {
                break;
            };
            replaced.extend(cmd.take_relay_reply());
            cmd = next;
        }
        (cmd, replaced)
    }

    /// Relay and Sensor Module commands are carried out at once; anything
    /// else waits until the end of the measurement. Returns whether the bus
    /// was used.
    fn immediate_command(
        &mut self,
        bus: &mut dyn I2cBus,
        relay: &mut Option<RelayModule>,
        io: &mut Option<SensorModule>,
        cmd: AcqCommand,
    ) -> bool {
        let (cmd, replaced) = if cmd.is_relay() {
            self.latest_relay_command(cmd)
        } else {
            (cmd, Vec::new())
        };
        let answer = |reply: Option<Reply<RelayInfo>>, result: Result<RelayInfo, AcqError>| {
            for r in replaced.iter().chain(reply.as_ref()) {
                let _ = r.send(result.clone());
            }
        };
        match cmd {
            AcqCommand::SetRelay(state, reply) => {
                self.pulse = None;
                let result = self.move_relay(bus, relay, state);
                answer(reply, result);
                true
            }
            AcqCommand::PulseRelay {
                state,
                duration,
                reply,
            } => {
                let result = self.start_pulse(bus, relay, state, duration);
                answer(reply, result);
                true
            }
            AcqCommand::SetIo(change, reply) => {
                let result = self.set_io(bus, io, change);
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
                true
            }
            other => {
                self.deferred.push_back(other);
                false
            }
        }
    }

    /// While a measurement waits for its sensors (until `until`, clock time),
    /// keep the relay and the Sensor Module responsive: switch on request,
    /// end pulses on time and read input C.
    fn measure_idle(
        &mut self,
        bus: &mut dyn I2cBus,
        relay: &mut Option<RelayModule>,
        io: &mut Option<SensorModule>,
        until: Duration,
    ) -> bool {
        let mut used = false;
        loop {
            if self.pulse.is_some_and(|p| p.left().is_zero()) {
                self.finish_pulse(bus, relay);
                used = true;
            }
            while let Ok(cmd) = self.rx.try_recv() {
                used |= self.immediate_command(bus, relay, io, cmd);
            }
            // A relay command takes the queue behind it along to wait for
            // the end of the cycle; Sensor Module commands in it run now.
            while let Some(i) = self.deferred.iter().position(AcqCommand::is_io) {
                let Some(cmd) = self.deferred.remove(i) else {
                    break;
                };
                used |= self.immediate_command(bus, relay, io, cmd);
            }
            // Not counted as using the bus: reading the GPIO leaves the I2C
            // switch where it is.
            if let Err(e) = self.poll_io(bus, io) {
                // The bridge is gone; the measurement's next transfer ends
                // the connection.
                debug!("Sensor Module input C: {e}");
            }
            let now = self.clock.now();
            if now >= until {
                return used;
            }
            self.clock.sleep((until - now).min(IDLE_SLICE));
        }
    }

    fn run(&mut self, opener: &mut Opener) {
        loop {
            if self.last_state.is_none() {
                self.emit_state(DeviceState::Searching);
            }
            match opener.open() {
                Ok(bus) => match self.run_connected(bus, opener) {
                    Exit::Shutdown => {
                        self.pulse = None;
                        // No longer watched, but not gone: no "gone" lines.
                        if self.last_relay.take().is_some() {
                            let _ = self.events.send(AcqEvent::Relay(None));
                        }
                        if self.last_nfc.take().is_some() {
                            let _ = self.events.send(AcqEvent::Nfc(None));
                        }
                        if self.last_gps.take().is_some() {
                            let _ = self.events.send(AcqEvent::Gps(None));
                        }
                        // Its outputs stay as they are: static, unlike a
                        // relay pulse, and set on purpose.
                        if self.last_io.take().is_some() {
                            let _ = self.events.send(AcqEvent::Io(None));
                        }
                        return;
                    }
                    Exit::Lost(e) => {
                        if self.pulse.take().is_some() {
                            warn!(
                                "bridge lost during a relay pulse; the relay stays switched over"
                            );
                        }
                        self.emit_relay(None);
                        self.emit_nfc(None);
                        self.emit_gps(None);
                        self.emit_io(None);
                        warn!("bridge lost: {e}");
                        self.emit_state(DeviceState::Searching);
                        // A bridge that opens but fails right away must not
                        // be reopened in a tight loop; commands are served.
                        if self.wait(RECONNECT_INTERVAL, None) == Flow::Shutdown {
                            return;
                        }
                    }
                },
                Err(e) => {
                    self.emit_state(DeviceState::Error {
                        kind: e.kind,
                        message: e.message,
                    });
                    self.resolve_rescan(Err(AcqError::NotConnected));
                    if self.wait(RECONNECT_INTERVAL, None) == Flow::Shutdown {
                        return;
                    }
                }
            }
        }
    }

    fn run_connected(&mut self, mut bus: Box<dyn I2cBus>, opener: &mut Opener) -> Exit {
        let bus = bus.as_mut();
        let mut device = bus.info().clone();
        self.recount(opener, &mut device);
        let _ = self.blink(bus, 1);
        let mut sensors = Sensors::new(self.config.channel)
            .with_state_dir(self.config.state_dir.clone())
            .with_climate_r1(self.config.climate_r1);
        let mut gps: Option<GpsModule> = None;
        let mut relay: Option<RelayModule> = None;
        let mut nfc: Option<NfcTag> = None;
        let mut io: Option<SensorModule> = None;
        let mut probed = self.clock.now();
        let mut failed_cycles = 0u32;
        let mut deadline: Option<Duration> = None;
        // Unplugged and plugged in again: a GPS Module rejected before may
        // well be back.
        self.gps_rejected_until = [None; 2];
        // Without sensors the loop comes round every 2 s; the NFC Tag, the
        // GPS Module, the bridge count and a Sensor Module already found are
        // looked at once a minute, as with sensors, so relay commands do not
        // wait behind them.
        let mut extras: Option<Duration> = None;

        loop {
            if sensors.is_empty() {
                if relay.is_none()
                    && let Err(e) = self.probe_relay(bus, &mut relay)
                {
                    return Exit::Lost(e);
                }
                // Looked for in every round like the relay, or after a
                // rescan it would be missing for a minute.
                if io.is_none()
                    && let Err(e) = self.probe_io(bus, &mut io)
                {
                    return Exit::Lost(e);
                }
                let now = self.clock.now();
                if extras.is_none_or(|t| now - t >= PROBE_INTERVAL) {
                    if let Err(e) = self.probe_nfc(bus, &mut nfc) {
                        return Exit::Lost(e);
                    }
                    if let Err(e) = self.probe_gps(bus, &mut gps) {
                        return Exit::Lost(e);
                    }
                    if let Err(e) = self.check_io(bus, &mut io) {
                        return Exit::Lost(e);
                    }
                    self.recount(opener, &mut device);
                    extras = Some(now);
                    probed = now;
                }
                match sensors.detect(bus, self.clock.as_ref()) {
                    // Failed cycles keep counting: sensors that are found
                    // again but still fail end in a reopen.
                    Ok(_) if !sensors.is_empty() => {
                        deadline = None;
                        self.report_sensors(&device, &sensors);
                    }
                    Ok(_) => {
                        self.resolve_rescan(Ok(RescanOutcome::NoModule));
                        self.emit_state(DeviceState::NoModule {
                            device: device.clone(),
                        });
                        let session = Session {
                            bus: &mut *bus,
                            sensors: &mut sensors,
                            relay: &mut relay,
                            nfc: &mut nfc,
                            gps: &mut gps,
                            io: &mut io,
                            ticking: false,
                        };
                        match self.wait(NO_MODULE_RETRY, Some(session)) {
                            Flow::Shutdown => {
                                return self.close(bus, &sensors, gps.as_ref(), &mut relay);
                            }
                            Flow::Lost(e) => return Exit::Lost(e),
                            Flow::Elapsed | Flow::Now => continue,
                        }
                    }
                    Err(e) => return Exit::Lost(e),
                }
            }

            if let Some(d) = deadline {
                let session = Session {
                    bus: &mut *bus,
                    sensors: &mut sensors,
                    relay: &mut relay,
                    nfc: &mut nfc,
                    gps: &mut gps,
                    io: &mut io,
                    ticking: true,
                };
                match self.wait(d, Some(session)) {
                    Flow::Shutdown => return self.close(bus, &sensors, gps.as_ref(), &mut relay),
                    Flow::Lost(e) => return Exit::Lost(e),
                    Flow::Elapsed | Flow::Now => {}
                }
                if sensors.is_empty() {
                    continue;
                }
            }

            // Let a relay pulse that ends during the probes or the cycle end first.
            if let Some(p) = self.pulse {
                let left = p.left();
                if left < PULSE_GUARD {
                    let session = Session {
                        bus: &mut *bus,
                        sensors: &mut sensors,
                        relay: &mut relay,
                        nfc: &mut nfc,
                        gps: &mut gps,
                        io: &mut io,
                        ticking: false,
                    };
                    match self.wait(left, Some(session)) {
                        Flow::Shutdown => {
                            return self.close(bus, &sensors, gps.as_ref(), &mut relay);
                        }
                        Flow::Lost(e) => return Exit::Lost(e),
                        Flow::Elapsed | Flow::Now => {}
                    }
                    if sensors.is_empty() {
                        continue;
                    }
                }
            }

            if self.clock.now() - probed >= PROBE_INTERVAL {
                self.recount(opener, &mut device);
                if relay.is_none()
                    && let Err(e) = self.probe_relay(bus, &mut relay)
                {
                    return Exit::Lost(e);
                }
                if let Err(e) = self.probe_nfc(bus, &mut nfc) {
                    return Exit::Lost(e);
                }
                if let Err(e) = self.probe_gps(bus, &mut gps) {
                    return Exit::Lost(e);
                }
                let io_found = if io.is_none() {
                    self.probe_io(bus, &mut io)
                } else {
                    self.check_io(bus, &mut io)
                };
                if let Err(e) = io_found {
                    return Exit::Lost(e);
                }
                match sensors.detect(bus, self.clock.as_ref()) {
                    Ok(true) => self.report_sensors(&device, &sensors),
                    Ok(false) => {}
                    Err(e) => return Exit::Lost(e),
                }
                probed = self.clock.now();
            }

            let ts = unix_ms();
            let clock = Arc::clone(&self.clock);
            let measured = sensors.measure_with(bus, clock.as_ref(), &mut |bus, until| {
                self.measure_idle(bus, &mut relay, &mut io, until)
            });
            match measured {
                Ok(reports) => {
                    let mut measured_any = false;
                    let mut errors = 0;
                    for (channel, report) in reports {
                        errors += report.errors.len() + usize::from(report.unreachable);
                        for (sensor, err) in &report.errors {
                            warn!("{} on channel {channel}: {err}", sensor.name());
                        }
                        if !report.values.is_empty() {
                            measured_any = true;
                            let _ = self.events.send(AcqEvent::Reading(Reading {
                                ts,
                                device: device.serial.clone(),
                                channel,
                                sensor: None,
                                values: report.values,
                                altitude: None,
                            }));
                        }
                        for (sensor, values) in report.extra {
                            measured_any = true;
                            let _ = self.events.send(AcqEvent::Reading(Reading {
                                ts,
                                device: device.serial.clone(),
                                channel,
                                sensor: Some(sensor),
                                values,
                                altitude: None,
                            }));
                        }
                    }
                    // No value is a failure only when parts or the switch
                    // said so: a CO2 Module still charging or a VOC-LP Tag
                    // still warming up has nothing to report yet.
                    if measured_any || errors == 0 {
                        failed_cycles = 0;
                    } else {
                        failed_cycles += 1;
                    }
                }
                Err(e) => return Exit::Lost(e),
            }
            // Parts that stopped answering were dropped, here or between
            // the cycles (a VOC-LP Tag served in the background).
            if !sensors.is_empty()
                && (self.last_state.as_ref().map(DeviceState::sources)
                    != Some(&sensors.sources()[..])
                    || self.last_state.as_ref().map(DeviceState::warnings)
                        != Some(&sensors.warnings()[..]))
            {
                self.report_sensors(&device, &sensors);
            }
            // Reopening the bridge forgets a running relay pulse, which would
            // leave the relay switched over for good; the bus itself works
            // (the relay still answers), so the reopen waits for its end.
            if failed_cycles >= FAILED_CYCLES_REOPEN && self.pulse.is_none() {
                return Exit::Lost(BusError::Protocol("no sensor responds".into()));
            }
            if failed_cycles == FAILED_CYCLES_REDETECT {
                let _ = bus.recover();
                sensors.forget();
            }
            deadline = Some(until_next_tick(self.config.interval));
        }
    }

    fn close(
        &mut self,
        bus: &mut dyn I2cBus,
        sensors: &Sensors,
        gps: Option<&GpsModule>,
        relay: &mut Option<RelayModule>,
    ) -> Exit {
        // A pulse ends with the program: a latching relay left switched over
        // would keep a heater or a pump running.
        if let Some(p) = self.pulse.take() {
            info!("stopping during a relay pulse: switching back");
            if let Err(e) = self.move_relay(bus, relay, p.back) {
                warn!("relay pulse could not switch back: {e}");
            }
        }
        sensors.stop(bus);
        if let Some(gps) = gps {
            let _ = gps.stop(bus);
        }
        let _ = bus.set_led(false);
        Exit::Shutdown
    }

    fn blink(&self, bus: &mut dyn I2cBus, times: usize) -> Result<(), BusError> {
        for i in 0..times {
            bus.set_led(true)?;
            self.clock.sleep(Duration::from_millis(150));
            bus.set_led(false)?;
            if i + 1 < times {
                self.clock.sleep(Duration::from_millis(150));
            }
        }
        Ok(())
    }

    /// Wait for `d` while handling commands and ending relay pulses on time.
    fn wait(&mut self, d: Duration, mut target: Option<Session<'_>>) -> Flow {
        let deadline = Instant::now() + d;
        loop {
            let now = Instant::now();
            let pulse_due = self
                .pulse
                .filter(|_| target.is_some())
                .map(|p| now + p.left());
            if let (Some(due), Some(s)) = (pulse_due, target.as_mut())
                && due <= now
            {
                self.finish_pulse(&mut *s.bus, s.relay);
                continue;
            }
            // The measurement first: a background job due at the same time
            // is served in the next wait.
            if now >= deadline {
                return Flow::Elapsed;
            }
            let background = target
                .as_ref()
                .and_then(Self::background_due)
                .map(|due| now + due.saturating_sub(self.clock.now()));
            if let (Some(due), Some(s)) = (background, target.as_mut())
                && due <= now
            {
                if let Err(e) = self.serve_background(s) {
                    return Flow::Lost(e);
                }
                continue;
            }
            let until = [pulse_due, background]
                .into_iter()
                .flatten()
                .fold(deadline, Instant::min);
            let cmd = match self.deferred.pop_front() {
                Some(cmd) => cmd,
                None => match self.rx.recv_timeout(until.saturating_duration_since(now)) {
                    Ok(cmd) => cmd,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return Flow::Shutdown,
                },
            };
            if (cmd.is_relay() || cmd.is_io())
                && let Some(s) = target.as_mut()
            {
                self.immediate_command(&mut *s.bus, s.relay, s.io, cmd);
                continue;
            }
            match cmd {
                AcqCommand::Shutdown => return Flow::Shutdown,
                AcqCommand::SetInterval(i) => {
                    self.config.interval = i.max(MIN_INTERVAL);
                    if target.as_ref().is_some_and(|t| t.ticking) {
                        // Re-align to the new interval.
                        return self.wait(until_next_tick(self.config.interval), target);
                    }
                }
                AcqCommand::SetChannel(mode) => {
                    self.config.channel = mode;
                    if let Some(s) = target.as_mut() {
                        s.sensors.set_mode(mode);
                        return Flow::Now;
                    }
                }
                AcqCommand::SetClimateR1(r1) => {
                    self.config.climate_r1 = r1;
                    if let Some(s) = target.as_mut() {
                        // The parts stay; the next cycle reports the new names.
                        s.sensors.set_climate_r1(r1);
                        return Flow::Now;
                    }
                }
                AcqCommand::Rescan(reply) => {
                    // Answered after the next detection (or failed open).
                    self.pending_rescan.extend(reply);
                    // A GPS Module plugged in where something else was.
                    self.gps_rejected_until = [None; 2];
                    if let Some(s) = target.as_mut() {
                        s.sensors.forget();
                        // Looked for again together with the sensors
                        // (unless a pulse still has to switch it back).
                        if self.pulse.is_none() {
                            *s.relay = None;
                        }
                        // Found again at once; one still configured keeps
                        // its outputs.
                        *s.io = None;
                    }
                    return Flow::Now;
                }
                AcqCommand::Identify(reply) => {
                    let result = match target.as_mut() {
                        Some(s) => self
                            .blink(&mut *s.bus, 3)
                            .map_err(|e| AcqError::Bus(e.to_string())),
                        None => Err(AcqError::NotConnected),
                    };
                    if let Some(reply) = reply {
                        let _ = reply.send(result);
                    }
                }
                AcqCommand::WriteNfcUrl(url, reply) => {
                    let result = match target.as_mut() {
                        Some(s) => self.write_nfc(s, &url),
                        None => Err(AcqError::NotConnected),
                    };
                    if let Some(reply) = reply {
                        let _ = reply.send(result);
                    }
                }
                AcqCommand::SetReadInputC(on) => {
                    // Kept for a module found later, or a bridge opened later.
                    self.config.read_input_c = on;
                    if let Some(s) = target.as_mut()
                        && let Some(module) = s.io.as_mut()
                    {
                        module.set_read_input(on);
                        // Read once before reporting, as when it is found.
                        if let Err(e) = module.poll_input(&mut *s.bus, self.clock.now()) {
                            return Flow::Lost(e);
                        }
                        let info = module.info();
                        self.emit_io(Some(info));
                    }
                }
                // Served above while connected.
                AcqCommand::SetRelay(_, reply) | AcqCommand::PulseRelay { reply, .. } => {
                    if let Some(reply) = reply {
                        let _ = reply.send(Err(AcqError::NotConnected));
                    }
                }
                AcqCommand::SetIo(_, reply) => {
                    if let Some(reply) = reply {
                        let _ = reply.send(Err(AcqError::NotConnected));
                    }
                }
            }
        }
    }
}

pub fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Time until the next wall-clock multiple of `interval`.
fn until_next_tick(interval: Duration) -> Duration {
    let interval_ms = interval.as_millis().max(1) as i64;
    let now = unix_ms();
    let next = (now / interval_ms + 1) * interval_ms;
    Duration::from_millis((next - now) as u64)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::bus::mock::{MockBus, MockClock};
    use crate::model::{ClimateRevision, DeviceErrorKind, ModuleKind, Values};
    use crate::sensor_module::{InputStatus, Pull};

    fn recv_until<F: Fn(&AcqEvent) -> bool>(rx: &Receiver<AcqEvent>, f: F) -> Option<AcqEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100))
                && f(&ev)
            {
                return Some(ev);
            }
        }
        None
    }

    #[test]
    fn measures_and_shuts_down() {
        let env = Arc::new(Mutex::new(Values {
            temperature: Some(21.0),
            humidity: Some(50.0),
            illuminance: Some(100.0),
            pressure: Some(100_000.0),
            co2: None,
            voc: None,
        }));
        let opener: Opener = Box::new(move || {
            Ok(
                Box::new(MockBus::with_climate(ClimateRevision::R2, 0, env.clone()))
                    as Box<dyn I2cBus>,
            )
        });
        let (tx, rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        let ready = recv_until(&rx, |e| {
            matches!(e, AcqEvent::Device(DeviceState::Ready { .. }))
        });
        assert!(ready.is_some());
        let reading = recv_until(&rx, |e| matches!(e, AcqEvent::Reading(_)));
        match reading {
            Some(AcqEvent::Reading(r)) => {
                assert_eq!(r.device, "SIMULATED");
                assert!(r.values.temperature.is_some());
            }
            other => panic!("unexpected {other:?}"),
        }
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn both_channels_are_measured_in_one_cycle() {
        let indoor = Arc::new(Mutex::new(Values {
            temperature: Some(22.0),
            ..Values::default()
        }));
        let outdoor = Arc::new(Mutex::new(Values {
            temperature: Some(4.0),
            humidity: Some(85.0),
            ..Values::default()
        }));
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R1, 0, indoor.clone());
            bus.attach(
                1,
                0x40,
                Box::new(crate::bus::mock::SimSht20::new(outdoor.clone())),
            );
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (tx, rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        let ready = recv_until(&rx, |e| {
            matches!(e, AcqEvent::Device(DeviceState::Ready { .. }))
        });
        let Some(AcqEvent::Device(DeviceState::Ready { sources, .. })) = ready else {
            panic!("not ready: {ready:?}");
        };
        assert_eq!(
            crate::model::modules(&sources),
            vec![
                (0, ModuleKind::ClimateModuleR1),
                (1, ModuleKind::HumidityTag)
            ]
        );
        let mut readings = Vec::new();
        while readings.len() < 2 {
            match recv_until(&rx, |e| matches!(e, AcqEvent::Reading(_))) {
                Some(AcqEvent::Reading(r)) => readings.push(r),
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(
            readings.iter().map(|r| r.channel).collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert_eq!(readings[0].ts, readings[1].ts, "one cycle, one timestamp");
        let t1 = readings[1].values.temperature.unwrap_or_default();
        assert!((t1 - 4.0).abs() < 0.1, "the tag's thermometer: {t1}");
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_bridge_that_fails_at_once_is_retried_slowly_and_still_shuts_down() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let opened = Arc::new(AtomicUsize::new(0));
        let count = opened.clone();
        let opener: Opener = Box::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
            let mut bus = MockBus::new();
            bus.inject = vec![BusError::Hid("gone".into()); 1000];
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (tx, _rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(opened.load(Ordering::Relaxed), 1, "no tight reopen loop");
        let started = Instant::now();
        acq.shutdown(Duration::from_secs(3));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "shutdown served"
        );
    }

    #[test]
    fn reports_open_errors() {
        let opener: Opener = Box::new(|| {
            Err(OpenError {
                kind: DeviceErrorKind::NotFound,
                message: "none".into(),
            })
        });
        let (tx, rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        let ev = recv_until(&rx, |e| {
            matches!(
                e,
                AcqEvent::Device(DeviceState::Error {
                    kind: DeviceErrorKind::NotFound,
                    ..
                })
            )
        });
        assert!(ev.is_some());
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn identify_and_rescan_reply() {
        let env = Arc::new(Mutex::new(Values::default()));
        let opener: Opener = Box::new(move || {
            Ok(
                Box::new(MockBus::with_climate(ClimateRevision::R1, 1, env.clone()))
                    as Box<dyn I2cBus>,
            )
        });
        let (tx, rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Reading(_))).is_some());

        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::Identify(Some(reply)));
        assert_eq!(done.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));

        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::Rescan(Some(reply)));
        match done.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(RescanOutcome::Found { sources })) => assert_eq!(
                crate::model::modules(&sources),
                vec![(1, ModuleKind::ClimateModuleR1)]
            ),
            other => panic!("unexpected {other:?}"),
        }
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn finds_the_nfc_tag_and_writes_a_url() {
        let opener: Opener = Box::new(move || {
            let env = Arc::new(Mutex::new(Values {
                temperature: Some(21.0),
                ..Values::default()
            }));
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, env);
            bus.attach(
                1,
                crate::nfc::ADDRESSES[0],
                Box::new(crate::bus::mock::SimNtag::new()),
            );
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (tx, rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        let found = recv_until(&rx, |e| matches!(e, AcqEvent::Nfc(Some(_))));
        let Some(AcqEvent::Nfc(Some(info))) = found else {
            panic!("no NFC Tag event");
        };
        assert_eq!((info.channel, info.url.as_deref()), (1, None));
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::WriteNfcUrl(
            "https://www.hardwario.com".into(),
            Some(reply),
        ));
        match done.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(info)) => assert_eq!(info.url.as_deref(), Some("https://www.hardwario.com")),
            other => panic!("unexpected {other:?}"),
        }
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq
            .sender()
            .send(AcqCommand::WriteNfcUrl(" ".into(), Some(reply)));
        assert!(matches!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Err(AcqError::Nfc(_)))
        ));
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn says_when_more_bridges_are_plugged_in() {
        struct Two;
        impl Bridges for Two {
            fn open(&mut self) -> Result<Box<dyn I2cBus>, OpenError> {
                let env = Arc::new(Mutex::new(Values {
                    temperature: Some(21.0),
                    ..Values::default()
                }));
                Ok(Box::new(MockBus::with_climate(ClimateRevision::R2, 0, env)) as Box<dyn I2cBus>)
            }
            fn count(&mut self) -> usize {
                2
            }
        }
        let (tx, rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            Box::new(Two),
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        let ready = recv_until(&rx, |e| {
            matches!(e, AcqEvent::Device(DeviceState::Ready { .. }))
        });
        let Some(AcqEvent::Device(DeviceState::Ready { device, .. })) = ready else {
            panic!("no ready state");
        };
        assert_eq!(device.bridges_connected, 2);
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn commands_report_not_connected() {
        let opener: Opener = Box::new(|| {
            Err(OpenError {
                kind: DeviceErrorKind::NotFound,
                message: "none".into(),
            })
        });
        let (tx, rx) = unbounded();
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(MockClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        assert!(
            recv_until(&rx, |e| matches!(
                e,
                AcqEvent::Device(DeviceState::Error { .. })
            ))
            .is_some()
        );
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::Identify(Some(reply)));
        assert_eq!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Err(AcqError::NotConnected))
        );
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::Rescan(Some(reply)));
        assert_eq!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Err(AcqError::NotConnected))
        );
        acq.shutdown(Duration::from_secs(2));
    }

    fn spawn_with(relay: bool) -> (Acquisition, Receiver<AcqEvent>) {
        let env = Arc::new(Mutex::new(Values::default()));
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R1, 0, env.clone());
            if relay {
                bus.attach(
                    1,
                    crate::relay::ADDR_DEFAULT,
                    Box::new(crate::bus::mock::SimTca9534a::new()),
                );
            }
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (tx, rx) = unbounded();
        match Acquisition::spawn(AcqConfig::default(), opener, Box::new(MockClock::new()), tx) {
            Ok(a) => (a, rx),
            Err(e) => panic!("spawn failed: {e}"),
        }
    }

    #[test]
    fn detects_and_switches_the_relay() {
        let (acq, rx) = spawn_with(true);
        let found = recv_until(&rx, |e| matches!(e, AcqEvent::Relay(Some(_))));
        let Some(AcqEvent::Relay(Some(info))) = found else {
            panic!("relay not reported: {found:?}");
        };
        assert_eq!((info.channel, info.state), (1, None));

        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::SetRelay(false, Some(reply)));
        let switched = done.recv_timeout(Duration::from_secs(5));
        assert!(matches!(
            switched,
            Ok(Ok(RelayInfo {
                state: Some(false),
                ..
            }))
        ));
        assert!(
            recv_until(&rx, |e| matches!(
                e,
                AcqEvent::Relay(Some(RelayInfo {
                    state: Some(false),
                    ..
                }))
            ))
            .is_some()
        );
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn pulse_switches_over_and_back() {
        let (acq, rx) = spawn_with(true);
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Relay(Some(_)))).is_some());
        let started = Instant::now();
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::PulseRelay {
            state: None,
            duration: MIN_PULSE,
            reply: Some(reply),
        });
        // Unknown state: pulses to false ...
        let first = done.recv_timeout(Duration::from_secs(5));
        match first {
            Ok(Ok(info)) => {
                assert_eq!(info.state, Some(false));
                assert!(info.pulse_until.is_some());
            }
            other => panic!("unexpected {other:?}"),
        }
        // ... and returns to true once the pulse has ended.
        let back = recv_until(&rx, |e| {
            matches!(
                e,
                AcqEvent::Relay(Some(RelayInfo {
                    state: Some(true),
                    pulse_until: None,
                    ..
                }))
            )
        });
        assert!(back.is_some());
        assert!(started.elapsed() >= MIN_PULSE);
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_pulse_ends_by_the_wall_clock_after_a_sleep() {
        // As after a sleep: the monotonic clock says an hour to go, the wall
        // clock that the end has passed.
        let slept = PendingPulse {
            due: Instant::now() + Duration::from_secs(3600),
            until_ms: unix_ms() - 1000,
            back: false,
            retries: 0,
        };
        assert!(slept.left().is_zero());
        let running = PendingPulse {
            until_ms: unix_ms() + 60_000,
            ..slept
        };
        assert!(running.left() > Duration::from_secs(59));
        assert!(running.left() <= Duration::from_secs(60));
        // A failed switch back is tried again a second later, by both
        // clocks: the pulse's own end has passed on the wall clock.
        let retry = slept.retry();
        assert!(retry.left() > Duration::from_millis(900));
        assert_eq!(retry.retries, 1);
    }

    #[test]
    fn stopping_during_a_pulse_switches_back() {
        let (acq, rx) = spawn_with(true);
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Relay(Some(_)))).is_some());
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::SetRelay(true, Some(reply)));
        assert!(matches!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Ok(_))
        ));
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::PulseRelay {
            state: Some(false),
            duration: Duration::from_secs(600),
            reply: Some(reply),
        });
        assert!(matches!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Ok(RelayInfo {
                state: Some(false),
                ..
            }))
        ));
        // The program stops long before the pulse would end: the latching
        // relay must not stay switched over.
        acq.shutdown(Duration::from_secs(3));
        let back = rx.try_iter().any(|e| {
            matches!(
                e,
                AcqEvent::Relay(Some(RelayInfo {
                    state: Some(true),
                    pulse_until: None,
                    ..
                }))
            )
        });
        assert!(back, "switched back to true on shutdown");
    }

    #[test]
    fn a_pulse_right_after_a_switch_lasts_its_full_length() {
        let (acq, rx) = spawn_with(true);
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Relay(Some(_)))).is_some());
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::SetRelay(true, Some(reply)));
        assert!(matches!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Ok(_))
        ));
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::PulseRelay {
            state: Some(false),
            duration: MIN_PULSE,
            reply: Some(reply),
        });
        let started = match done.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(info)) => info.pulse_until.unwrap_or(0),
            other => panic!("unexpected {other:?}"),
        };
        // The reported end is a full pulse after the switch.
        assert!(started - unix_ms() >= MIN_PULSE.as_millis() as i64 - 50);
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn setting_a_state_ends_a_pulse_early() {
        let (acq, rx) = spawn_with(true);
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Relay(Some(_)))).is_some());
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::PulseRelay {
            state: Some(false),
            duration: Duration::from_secs(60),
            reply: Some(reply),
        });
        assert!(matches!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Ok(_))
        ));
        // The dashboard's "end now": move back to where the pulse returns to.
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::SetRelay(true, Some(reply)));
        match done.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(info)) => {
                assert_eq!(info.state, Some(true));
                assert_eq!(info.pulse_until, None, "the pulse is over");
            }
            other => panic!("unexpected {other:?}"),
        }
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn relay_commands_without_a_relay() {
        let (acq, rx) = spawn_with(false);
        assert!(
            recv_until(&rx, |e| matches!(
                e,
                AcqEvent::Device(DeviceState::Ready { .. })
            ))
            .is_some()
        );
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::SetRelay(true, Some(reply)));
        assert_eq!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Err(AcqError::NoRelay))
        );
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn tick_alignment() {
        let d = until_next_tick(Duration::from_secs(10));
        assert!(d <= Duration::from_secs(10));
    }

    /// A clock `scale` times faster than real time, for the CO2 Module's
    /// first minute and the background jobs.
    struct FastClock {
        origin: Instant,
        scale: u32,
    }

    impl Clock for FastClock {
        fn now(&self) -> Duration {
            self.origin.elapsed() * self.scale
        }

        fn sleep(&self, d: Duration) {
            std::thread::sleep(d / self.scale);
        }
    }

    fn fast(scale: u32) -> Box<dyn Clock> {
        Box::new(FastClock {
            origin: Instant::now(),
            scale,
        })
    }

    /// A bus that can be unplugged: every transfer then fails as USB does.
    struct Unpluggable {
        inner: MockBus,
        gone: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Unpluggable {
        fn check(&mut self) -> Result<(), BusError> {
            self.inner.log.clear();
            if self.gone.load(std::sync::atomic::Ordering::Relaxed) {
                Err(BusError::Hid("unplugged".into()))
            } else {
                Ok(())
            }
        }
    }

    impl I2cBus for Unpluggable {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            self.check()?;
            self.inner.write(addr, data)
        }

        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.check()?;
            self.inner.read(addr, buf)
        }

        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.check()?;
            self.inner.write_read(addr, wr, rd)
        }

        fn recover(&mut self) -> Result<(), BusError> {
            Ok(())
        }

        fn set_led(&mut self, _on: bool) -> Result<(), BusError> {
            self.check()
        }

        // Explicit, or the trait's default ("cannot read the pin") would
        // stop input C from being read at all.
        fn header_p7(&mut self) -> Result<Option<bool>, BusError> {
            self.check()?;
            self.inner.header_p7()
        }

        fn info(&self) -> &DeviceInfo {
            self.inner.info()
        }
    }

    fn spawn_fast(opener: Opener, scale: u32) -> (Acquisition, Receiver<AcqEvent>) {
        let (tx, rx) = unbounded();
        let config = AcqConfig {
            interval: Duration::from_secs(2),
            ..AcqConfig::default()
        };
        match Acquisition::spawn(config, opener, fast(scale), tx) {
            Ok(a) => (a, rx),
            Err(e) => panic!("spawn failed: {e}"),
        }
    }

    #[test]
    fn unplugging_with_background_jobs_reconnects() {
        use crate::bus::mock::{attach_gps_module, attach_sgpc3};
        let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let g = gone.clone();
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            attach_sgpc3(&mut bus, 0);
            attach_gps_module(&mut bus, 1);
            Ok(Box::new(Unpluggable {
                inner: bus,
                gone: g.clone(),
            }) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_fast(opener, 100);
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Reading(_))).is_some());
        // Unplugged between measurements, with TVOC and GPS jobs due: the
        // loss is noticed instead of the jobs being served again forever.
        gone.store(true, std::sync::atomic::Ordering::Relaxed);
        let searching = recv_until(&rx, |e| {
            matches!(e, AcqEvent::Device(DeviceState::Searching))
        });
        assert!(searching.is_some(), "the lost bridge is noticed");
        let started = Instant::now();
        acq.shutdown(Duration::from_secs(2));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "shutdown served"
        );
    }

    #[test]
    fn a_co2_module_alone_is_measured_after_its_first_charge() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let opens = Arc::new(AtomicUsize::new(0));
        let count = opens.clone();
        let opener: Opener = Box::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
            let mut bus = MockBus::new();
            crate::bus::mock::attach_co2_module(&mut bus, 0);
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_fast(opener, 100);
        // The empty cycles of the first minute are no failures.
        let reading = recv_until(
            &rx,
            |e| matches!(e, AcqEvent::Reading(r) if r.values.co2.is_some()),
        );
        assert!(reading.is_some(), "a CO2 value after the first charge");
        assert_eq!(opens.load(Ordering::Relaxed), 1, "never reopened");
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_voc_tag_dropped_between_cycles_leaves_the_sources() {
        use crate::model::Metric;
        let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let g = gone.clone();
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            let sgp = crate::bus::mock::attach_sgpc3(&mut bus, 1);
            let g = g.clone();
            // The tag stops answering its measurements once `gone` is set.
            std::thread::spawn(move || {
                while !g.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if let Ok(mut s) = sgp.lock() {
                    s.mute = true;
                }
            });
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_fast(opener, 20);
        let with_voc = |e: &AcqEvent, voc: bool| {
            matches!(e, AcqEvent::Device(DeviceState::Ready { sources, .. })
                if sources.iter().any(|s| s.metric == Metric::Voc) == voc)
        };
        assert!(recv_until(&rx, |e| with_voc(e, true)).is_some());
        gone.store(true, std::sync::atomic::Ordering::Relaxed);
        // Three failed measurements, 30 s apart: 4.5 s at 20 times speed.
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut dropped = false;
        while Instant::now() < deadline && !dropped {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100)) {
                dropped = with_voc(&ev, false);
            }
        }
        assert!(dropped, "the sources no longer list the VOC-LP Tag");
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_gps_module_is_found_next_to_another_device_at_its_address() {
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            // Something else at 0x21 on channel 0, the GPS Module on 1.
            bus.attach(
                0,
                crate::gps::EXPANDER,
                Box::new(crate::bus::mock::SimTca9534a::new()),
            );
            let gps = crate::bus::mock::attach_gps_module(&mut bus, 1);
            if let Ok(mut g) = gps.lock() {
                g.position = Some((50.0, 15.0, 300.0));
                g.satellites = 8;
            }
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_fast(opener, 100);
        // The waits between cycles run in real time: the foreign expander
        // fails three polls, one per 2 s cycle, before channel 1 is tried.
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut found = None;
        while found.is_none() && Instant::now() < deadline {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100))
                && matches!(&ev, AcqEvent::Gps(Some(g)) if g.fix)
            {
                found = Some(ev);
            }
        }
        match found {
            Some(AcqEvent::Gps(Some(g))) => assert_eq!(g.channel, 1),
            other => panic!("no GPS fix: {other:?}"),
        }
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_burst_of_relay_commands_switches_once_and_answers_all() {
        let env = Arc::new(Mutex::new(Values::default()));
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R1, 0, env.clone());
            bus.attach(
                1,
                crate::relay::ADDR_DEFAULT,
                Box::new(crate::bus::mock::SimTca9534a::new()),
            );
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        });
        let (tx, rx) = unbounded();
        // Real time: each switch waits for the coil capacitor.
        let acq = match Acquisition::spawn(
            AcqConfig::default(),
            opener,
            Box::new(SystemClock::new()),
            tx,
        ) {
            Ok(a) => a,
            Err(e) => panic!("spawn failed: {e}"),
        };
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Relay(Some(_)))).is_some());
        let mut replies = Vec::new();
        for i in 0..10 {
            let (reply, done) = crossbeam_channel::bounded(1);
            let _ = acq
                .sender()
                .send(AcqCommand::SetRelay(i % 2 == 0, Some(reply)));
            replies.push(done);
        }
        for done in &replies {
            let answer = done.recv_timeout(Duration::from_secs(5));
            assert!(
                matches!(answer, Ok(Ok(_))),
                "every caller is answered: {answer:?}"
            );
        }
        let last = replies[9].try_recv();
        assert!(last.is_err(), "one answer each");
        // The last command decides, and the relay switched far fewer times
        // than it was told to.
        std::thread::sleep(Duration::from_millis(200));
        let switches = rx
            .try_iter()
            .filter(|e| matches!(e, AcqEvent::Relay(Some(r)) if r.state.is_some()))
            .count();
        assert!(switches <= 3, "{switches} switches for 10 commands");
        acq.shutdown(Duration::from_secs(2));
    }

    /// The switch stops answering (a module holding the bus): every channel
    /// is unreachable, which must count as failed cycles and recover the bus.
    struct StuckSwitch {
        inner: MockBus,
        stuck: Arc<std::sync::atomic::AtomicBool>,
        recovers: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl I2cBus for StuckSwitch {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            if addr == crate::climate::SWITCH_ADDR
                && self.stuck.load(std::sync::atomic::Ordering::Relaxed)
            {
                return Err(BusError::Timeout);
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
            self.recovers
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        }

        fn info(&self) -> &DeviceInfo {
            self.inner.info()
        }
    }

    #[test]
    fn a_stuck_switch_is_recovered() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let stuck = Arc::new(AtomicBool::new(false));
        let recovers = Arc::new(AtomicUsize::new(0));
        let (s, r) = (stuck.clone(), recovers.clone());
        let opener: Opener = Box::new(move || {
            Ok(Box::new(StuckSwitch {
                inner: MockBus::with_climate(ClimateRevision::R2, 0, Arc::default()),
                stuck: s.clone(),
                recovers: r.clone(),
            }) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_fast(opener, 1);
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Reading(_))).is_some());
        stuck.store(true, Ordering::Relaxed);
        // Three failed cycles, 2 s apart.
        let deadline = Instant::now() + Duration::from_secs(14);
        while recovers.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let n = recovers.load(Ordering::Relaxed);
        acq.shutdown(Duration::from_secs(2));
        assert!(n > 0, "the bus was never recovered");
    }

    /// The level of header pin P7 (input C), shared with every bus an
    /// opener makes.
    type Level = Arc<Mutex<Option<bool>>>;

    fn set_level(level: &Level, high: Option<bool>) {
        if let Ok(mut l) = level.lock() {
            *l = high;
        }
    }

    /// The simulated Sensor Modules an opener attached, the newest last.
    type Attached = Arc<Mutex<Vec<Arc<Mutex<crate::bus::mock::SimSensorModule>>>>>;

    /// The newest module's registers: input, output, polarity, config.
    fn regs(attached: &Attached) -> [u8; 4] {
        attached
            .lock()
            .ok()
            .and_then(|a| a.last().and_then(|m| m.lock().ok().map(|m| m.regs)))
            .unwrap_or_default()
    }

    /// A Climate Module R2 on channel 0 and a Sensor Module R1.1 (or R1.0)
    /// on `channel`.
    fn io_opener(channel: usize, r1_1: bool, level: &Level, attached: &Attached) -> Opener {
        let (level, attached) = (level.clone(), attached.clone());
        Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            let module = crate::bus::mock::attach_sensor_module(&mut bus, channel, r1_1);
            if let Ok(mut a) = attached.lock() {
                a.push(module);
            }
            bus.p7 = level.clone();
            Ok(Box::new(bus) as Box<dyn I2cBus>)
        })
    }

    /// The second measurement is up to a day away: in between, only the
    /// background jobs use the bus. Input C is read by the clock, so tests
    /// of it need one that runs (with `MockClock` it is never due).
    fn spawn_io(
        opener: Opener,
        read_input_c: bool,
        clock: Box<dyn Clock>,
    ) -> (Acquisition, Receiver<AcqEvent>) {
        let (tx, rx) = unbounded();
        let config = AcqConfig {
            interval: Duration::from_secs(86_400),
            read_input_c,
            ..AcqConfig::default()
        };
        match Acquisition::spawn(config, opener, clock, tx) {
            Ok(a) => (a, rx),
            Err(e) => panic!("spawn failed: {e}"),
        }
    }

    fn set_io(acq: &Acquisition, change: IoChange) -> Result<SensorModuleInfo, AcqError> {
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::SetIo(change, Some(reply)));
        match done.recv_timeout(Duration::from_secs(5)) {
            Ok(result) => result,
            Err(e) => panic!("no answer to SetIo: {e}"),
        }
    }

    /// The next Sensor Module state reported that satisfies `f`.
    fn io_until(
        rx: &Receiver<AcqEvent>,
        f: impl Fn(&SensorModuleInfo) -> bool,
    ) -> Option<SensorModuleInfo> {
        match recv_until(rx, |e| matches!(e, AcqEvent::Io(Some(i)) if f(i))) {
            Some(AcqEvent::Io(info)) => info,
            _ => None,
        }
    }

    fn outputs(info: &Result<SensorModuleInfo, AcqError>) -> Option<(Option<bool>, Pull, Pull)> {
        info.as_ref().ok().map(|i| (i.vdd, i.a, i.b))
    }

    #[test]
    fn detects_the_sensor_module_and_sets_its_outputs() {
        use crate::sensor_module::{A_4K7, A_56R, ADDRESS, ALL_OFF, B_56R, CONFIG, VDD};
        let attached = Attached::default();
        let opener = io_opener(1, true, &Level::default(), &attached);
        let (acq, rx) = spawn_io(opener, false, Box::new(MockClock::new()));
        assert_eq!(
            io_until(&rx, |_| true),
            Some(SensorModuleInfo {
                channel: 1,
                address: ADDRESS,
                revision: Revision::R1_1,
                vdd: Some(false),
                a: Pull::Off,
                b: Pull::Off,
                c: None,
                c_status: InputStatus::Disabled,
            })
        );

        let change = IoChange {
            vdd: Some(true),
            a: Some(Pull::PullUp4k7),
            b: Some(Pull::PullUp56r),
        };
        assert_eq!(
            outputs(&set_io(&acq, change)),
            Some((Some(true), Pull::PullUp4k7, Pull::PullUp56r))
        );
        assert_eq!(regs(&attached)[1], ALL_OFF & !VDD & !A_4K7 & !B_56R);
        assert!(
            io_until(&rx, |i| i.vdd == Some(true)).is_some(),
            "the change is reported"
        );

        // Only what is named changes.
        let a_off = IoChange {
            a: Some(Pull::Off),
            ..IoChange::default()
        };
        let info = set_io(&acq, a_off);
        assert_eq!(
            outputs(&info),
            Some((Some(true), Pull::Off, Pull::PullUp56r))
        );
        // An empty change answers with the state.
        assert_eq!(set_io(&acq, IoChange::default()), info);

        // Another program switched A meanwhile. A rescan forgets the module
        // and finds it again: still configured, it keeps its outputs.
        let theirs = ALL_OFF & !VDD & !A_56R & !B_56R;
        if let Ok(a) = attached.lock()
            && let Some(Ok(mut m)) = a.last().map(|m| m.lock())
        {
            m.regs[1] = theirs;
        }
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::Rescan(Some(reply)));
        assert!(matches!(
            done.recv_timeout(Duration::from_secs(5)),
            Ok(Ok(RescanOutcome::Found { .. }))
        ));
        assert_eq!(
            outputs(&set_io(&acq, IoChange::default())),
            Some((Some(true), Pull::PullUp56r, Pull::PullUp56r))
        );
        assert_eq!(regs(&attached)[1], theirs, "nothing was switched");
        assert_eq!(regs(&attached)[3], CONFIG);
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn io_commands_without_a_sensor_module() {
        let vdd = IoChange {
            vdd: Some(true),
            ..IoChange::default()
        };
        let (acq, rx) = spawn_with(false);
        assert!(
            recv_until(&rx, |e| matches!(
                e,
                AcqEvent::Device(DeviceState::Ready { .. })
            ))
            .is_some()
        );
        assert_eq!(set_io(&acq, vdd), Err(AcqError::NoSensorModule));
        assert_eq!(
            set_io(&acq, IoChange::default()),
            Err(AcqError::NoSensorModule)
        );
        acq.shutdown(Duration::from_secs(2));
        assert!(
            !rx.try_iter().any(|e| matches!(e, AcqEvent::Io(_))),
            "no Sensor Module, no news of one"
        );

        // No bridge at all.
        let opener: Opener = Box::new(|| {
            Err(OpenError {
                kind: DeviceErrorKind::NotFound,
                message: "none".into(),
            })
        });
        let (acq, rx) = spawn_io(opener, false, Box::new(MockClock::new()));
        assert!(
            recv_until(&rx, |e| matches!(
                e,
                AcqEvent::Device(DeviceState::Error { .. })
            ))
            .is_some()
        );
        assert_eq!(set_io(&acq, vdd), Err(AcqError::NotConnected));
        // Kept for the next bridge; nothing to answer.
        let _ = acq.sender().send(AcqCommand::SetReadInputC(true));
        let started = Instant::now();
        acq.shutdown(Duration::from_secs(2));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "shutdown served"
        );
    }

    #[test]
    fn vdd_on_a_sensor_module_r1_0_is_refused() {
        use crate::sensor_module::{A_4K7, ALL_OFF};
        let attached = Attached::default();
        let level = Level::new(Mutex::new(Some(true)));
        let opener = io_opener(0, false, &level, &attached);
        let (acq, rx) = spawn_io(opener, true, Box::new(MockClock::new()));
        let Some(info) = io_until(&rx, |_| true) else {
            panic!("no Sensor Module reported");
        };
        assert_eq!((info.revision, info.vdd), (Revision::R1_0, None));
        // Reading input C is on, but R1.0 has no terminal C.
        assert_eq!((info.c, info.c_status), (None, InputStatus::NotAvailable));

        let vdd = IoChange {
            vdd: Some(true),
            ..IoChange::default()
        };
        assert_eq!(set_io(&acq, vdd), Err(AcqError::NoVddSwitch));
        // Refused whole: A is not switched either.
        let with_a = IoChange {
            a: Some(Pull::PullUp4k7),
            ..vdd
        };
        assert_eq!(set_io(&acq, with_a), Err(AcqError::NoVddSwitch));
        assert_eq!(regs(&attached)[1], ALL_OFF);

        // The pull-ups work.
        let a = IoChange {
            a: Some(Pull::PullUp4k7),
            ..IoChange::default()
        };
        assert_eq!(
            outputs(&set_io(&acq, a)),
            Some((None, Pull::PullUp4k7, Pull::Off))
        );
        assert_eq!(regs(&attached)[1], ALL_OFF & !A_4K7);
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn input_c_changes_are_reported_while_enabled() {
        let level = Level::new(Mutex::new(Some(true)));
        let opener = io_opener(0, true, &level, &Attached::default());
        let (acq, rx) = spawn_io(opener, true, Box::new(SystemClock::new()));
        let high = io_until(&rx, |i| i.c == Some(true));
        assert!(
            matches!(
                high,
                Some(SensorModuleInfo {
                    c_status: InputStatus::Ok,
                    ..
                })
            ),
            "{high:?}"
        );
        set_level(&level, Some(false));
        assert!(io_until(&rx, |i| i.c == Some(false)).is_some(), "pressed");
        set_level(&level, Some(true));
        assert!(io_until(&rx, |i| i.c == Some(true)).is_some(), "released");
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn turning_input_c_off_reports_it_disabled() {
        let level = Level::new(Mutex::new(Some(false)));
        let opener = io_opener(1, true, &level, &Attached::default());
        let (acq, rx) = spawn_io(opener, false, Box::new(SystemClock::new()));
        assert!(io_until(&rx, |i| i.c_status == InputStatus::Disabled).is_some());

        let _ = acq.sender().send(AcqCommand::SetReadInputC(true));
        let low = io_until(&rx, |i| i.c == Some(false));
        assert!(
            matches!(
                low,
                Some(SensorModuleInfo {
                    c_status: InputStatus::Ok,
                    ..
                })
            ),
            "{low:?}"
        );

        let _ = acq.sender().send(AcqCommand::SetReadInputC(false));
        let off = io_until(&rx, |i| i.c_status == InputStatus::Disabled);
        assert!(
            matches!(off, Some(SensorModuleInfo { c: None, .. })),
            "{off:?}"
        );
        // No longer read: a new level is not reported.
        set_level(&level, Some(true));
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !rx.try_iter()
                .any(|e| matches!(e, AcqEvent::Io(Some(i)) if i.c.is_some())),
            "input C read while off"
        );
        acq.shutdown(Duration::from_secs(2));
    }

    /// Hands commands to the acquisition from inside a measurement, when the
    /// barometer is told to convert: the cycle then waits for it.
    struct Midway {
        inner: MockBus,
        to: Option<Sender<AcqCommand>>,
        commands: Vec<AcqCommand>,
    }

    impl I2cBus for Midway {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            use crate::sensors::mpl3115a2::{ADDR, CTRL_BAROMETER, CTRL_ONE_SHOT, REG_CTRL_REG1};
            let result = self.inner.write(addr, data);
            if addr == ADDR
                && data == [REG_CTRL_REG1, CTRL_BAROMETER | CTRL_ONE_SHOT]
                && let Some(to) = &self.to
            {
                for cmd in self.commands.drain(..) {
                    let _ = to.send(cmd);
                }
            }
            result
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

        fn header_p7(&mut self) -> Result<Option<bool>, BusError> {
            self.inner.header_p7()
        }

        fn info(&self) -> &DeviceInfo {
            self.inner.info()
        }
    }

    /// The first measurement, with `commands` handed in midway (`Midway`):
    /// a Climate Module R2 on channel 0, and on channel 1 a Sensor Module
    /// and with `relay` a Relay Module. Switching those moves the I2C switch
    /// away from the sensors. Returns the events before the cycle's reading,
    /// and the reading.
    fn measure_with_commands(commands: Vec<AcqCommand>, relay: bool) -> (Vec<AcqEvent>, Reading) {
        let (give, take) = crossbeam_channel::bounded::<Sender<AcqCommand>>(1);
        let mut commands = commands;
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            if relay {
                bus.attach(
                    1,
                    crate::relay::ADDR_DEFAULT,
                    Box::new(crate::bus::mock::SimTca9534a::new()),
                );
            }
            crate::bus::mock::attach_sensor_module(&mut bus, 1, true);
            Ok(Box::new(Midway {
                inner: bus,
                to: take.recv_timeout(Duration::from_secs(5)).ok(),
                commands: std::mem::take(&mut commands),
            }) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_io(opener, false, Box::new(MockClock::new()));
        let _ = give.send(acq.sender());

        let mut before = Vec::new();
        let reading = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(AcqEvent::Reading(r)) => break r,
                Ok(ev) => before.push(ev),
                Err(e) => panic!("no reading: {e}"),
            }
        };
        acq.shutdown(Duration::from_secs(2));
        (before, reading)
    }

    /// The cycle went back to its own channel for the slow sensors.
    fn assert_measured_on_channel_0(reading: &Reading) {
        assert_eq!(reading.channel, 0);
        assert!(
            reading.values.pressure.is_some() && reading.values.illuminance.is_some(),
            "{:?}",
            reading.values
        );
    }

    #[test]
    fn an_io_command_during_a_measurement_runs_within_the_cycle() {
        let (relay_reply, relay_done) = crossbeam_channel::bounded(1);
        let (io_reply, io_done) = crossbeam_channel::bounded(1);
        let vdd = IoChange {
            vdd: Some(true),
            ..IoChange::default()
        };
        // An I/O command right behind a relay command: the relay command
        // takes the queue along, and the I/O command must not wait there
        // for the end of the cycle.
        let commands = vec![
            AcqCommand::SetRelay(true, Some(relay_reply)),
            AcqCommand::SetIo(vdd, Some(io_reply)),
        ];
        let (before, reading) = measure_with_commands(commands, true);
        assert!(
            before
                .iter()
                .any(|e| matches!(e, AcqEvent::Io(Some(i)) if i.vdd == Some(true))),
            "the outputs are set within the cycle: {before:?}"
        );
        assert!(
            before
                .iter()
                .any(|e| matches!(e, AcqEvent::Relay(Some(r)) if r.state == Some(true))),
            "the relay is switched within the cycle: {before:?}"
        );
        assert!(matches!(
            io_done.try_recv(),
            Ok(Ok(SensorModuleInfo {
                vdd: Some(true),
                ..
            }))
        ));
        assert!(matches!(relay_done.try_recv(), Ok(Ok(_))));
        assert_measured_on_channel_0(&reading);
    }

    #[test]
    fn an_io_command_alone_during_a_measurement_runs_within_the_cycle() {
        // Straight from the queue, with no relay command to take it along
        // and no relay to move the I2C switch: the I/O command alone must
        // bring the cycle back to its channel.
        let (io_reply, io_done) = crossbeam_channel::bounded(1);
        let vdd = IoChange {
            vdd: Some(true),
            ..IoChange::default()
        };
        let (before, reading) =
            measure_with_commands(vec![AcqCommand::SetIo(vdd, Some(io_reply))], false);
        assert!(
            before
                .iter()
                .any(|e| matches!(e, AcqEvent::Io(Some(i)) if i.vdd == Some(true))),
            "the outputs are set within the cycle: {before:?}"
        );
        assert!(matches!(
            io_done.try_recv(),
            Ok(Ok(SensorModuleInfo {
                vdd: Some(true),
                ..
            }))
        ));
        assert_measured_on_channel_0(&reading);
    }

    /// Lets the Sensor Module stop answering, as when it is pulled off a
    /// bridge that stays.
    struct ModuleGone {
        inner: MockBus,
        gone: Arc<std::sync::atomic::AtomicBool>,
    }

    impl ModuleGone {
        fn check(&self, addr: u8) -> Result<(), BusError> {
            if addr == crate::sensor_module::ADDRESS
                && self.gone.load(std::sync::atomic::Ordering::Relaxed)
            {
                Err(BusError::AddrNack)
            } else {
                Ok(())
            }
        }
    }

    impl I2cBus for ModuleGone {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            self.check(addr)?;
            self.inner.write(addr, data)
        }

        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.check(addr)?;
            self.inner.read(addr, buf)
        }

        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.check(addr)?;
            self.inner.write_read(addr, wr, rd)
        }

        fn recover(&mut self) -> Result<(), BusError> {
            self.inner.recover()
        }

        fn header_p7(&mut self) -> Result<Option<bool>, BusError> {
            self.inner.header_p7()
        }

        fn info(&self) -> &DeviceInfo {
            self.inner.info()
        }
    }

    #[test]
    fn a_sensor_module_that_stops_answering_is_forgotten() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let gone = Arc::new(AtomicBool::new(false));
        let g = gone.clone();
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            crate::bus::mock::attach_sensor_module(&mut bus, 1, true);
            Ok(Box::new(ModuleGone {
                inner: bus,
                gone: g.clone(),
            }) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_io(opener, false, Box::new(MockClock::new()));
        assert!(io_until(&rx, |_| true).is_some());
        // Past the first round's probes and check: from here on only the
        // command reaches the module.
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Reading(_))).is_some());

        gone.store(true, Ordering::Relaxed);
        let vdd = IoChange {
            vdd: Some(true),
            ..IoChange::default()
        };
        let failed = set_io(&acq, vdd);
        assert!(matches!(failed, Err(AcqError::Bus(_))), "{failed:?}");
        assert!(
            recv_until(&rx, |e| matches!(e, AcqEvent::Io(None))).is_some(),
            "the module is reported gone"
        );
        assert_eq!(set_io(&acq, vdd), Err(AcqError::NoSensorModule));
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn the_minute_check_sets_a_power_cycled_sensor_module_up_again() {
        use crate::sensor_module::CONFIG;
        let attached = Attached::default();
        let opener = io_opener(1, true, &Level::default(), &attached);
        // A hundred times faster: the minute between checks passes before
        // every cycle.
        let (acq, rx) = spawn_fast(opener, 100);
        assert!(io_until(&rx, |_| true).is_some());

        let change = IoChange {
            vdd: Some(true),
            a: Some(Pull::PullUp56r),
            b: None,
        };
        assert_eq!(
            outputs(&set_io(&acq, change)),
            Some((Some(true), Pull::PullUp56r, Pull::Off))
        );
        if let Ok(a) = attached.lock()
            && let Some(Ok(mut m)) = a.last().map(|m| m.lock())
        {
            m.power_cycle();
        }
        // No command: only the minute check can notice.
        let info = io_until(&rx, |i| i.vdd == Some(false));
        assert_eq!(
            info.map(|i| (i.vdd, i.a, i.b)),
            Some((Some(false), Pull::Off, Pull::Off)),
            "the module is set up again and reported"
        );
        assert_eq!(regs(&attached)[3], CONFIG);
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn the_minute_check_notices_an_unplugged_sensor_module() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let gone = Arc::new(AtomicBool::new(false));
        let g = gone.clone();
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            crate::bus::mock::attach_sensor_module(&mut bus, 1, true);
            Ok(Box::new(ModuleGone {
                inner: bus,
                gone: g.clone(),
            }) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_fast(opener, 100);
        assert!(io_until(&rx, |_| true).is_some());

        // No command: only the minute check can notice.
        gone.store(true, Ordering::Relaxed);
        assert!(
            recv_until(&rx, |e| matches!(e, AcqEvent::Io(None))).is_some(),
            "the module is reported gone"
        );
        gone.store(false, Ordering::Relaxed);
        assert!(
            io_until(&rx, |_| true).is_some(),
            "and found again once it answers"
        );
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn input_c_without_gpio_is_unsupported_from_the_first_report() {
        // `Level::default()`: the bus cannot read header pin P7, as i2c-dev
        // with the hid_ft260 driver. No report may first call input C
        // readable.
        let unsupported = |i: &Option<SensorModuleInfo>| {
            matches!(
                i,
                Some(SensorModuleInfo {
                    c: None,
                    c_status: InputStatus::Unsupported,
                    ..
                })
            )
        };

        // Read from the start.
        let opener = io_opener(1, true, &Level::default(), &Attached::default());
        let (acq, rx) = spawn_io(opener, true, Box::new(MockClock::new()));
        let first = recv_until(&rx, |e| matches!(e, AcqEvent::Io(_)));
        assert!(
            matches!(&first, Some(AcqEvent::Io(i)) if unsupported(i)),
            "{first:?}"
        );
        acq.shutdown(Duration::from_secs(2));

        // Turned on later.
        let opener = io_opener(1, true, &Level::default(), &Attached::default());
        let (acq, rx) = spawn_io(opener, false, Box::new(MockClock::new()));
        assert!(io_until(&rx, |i| i.c_status == InputStatus::Disabled).is_some());
        let _ = acq.sender().send(AcqCommand::SetReadInputC(true));
        let next = recv_until(&rx, |e| matches!(e, AcqEvent::Io(_)));
        assert!(
            matches!(&next, Some(AcqEvent::Io(i)) if unsupported(i)),
            "{next:?}"
        );
        acq.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn unplugging_while_polling_input_c_reconnects() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let gone = Arc::new(AtomicBool::new(false));
        let g = gone.clone();
        let opener: Opener = Box::new(move || {
            let mut bus = MockBus::with_climate(ClimateRevision::R2, 0, Arc::default());
            crate::bus::mock::attach_sensor_module(&mut bus, 1, true);
            bus.p7 = Arc::new(Mutex::new(Some(true)));
            Ok(Box::new(Unpluggable {
                inner: bus,
                gone: g.clone(),
            }) as Box<dyn I2cBus>)
        });
        let (acq, rx) = spawn_io(opener, true, Box::new(SystemClock::new()));
        // Measured once and input C read: the next measurement is up to a
        // day away, and only reading input C uses the bridge.
        let (mut measured, mut high) = (false, false);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !(measured && high) && Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(AcqEvent::Reading(_)) => measured = true,
                Ok(AcqEvent::Io(Some(i))) if i.c == Some(true) => high = true,
                _ => {}
            }
        }
        assert!(measured && high, "measured {measured}, input C read {high}");

        gone.store(true, Ordering::Relaxed);
        assert!(
            recv_until(&rx, |e| matches!(e, AcqEvent::Io(None))).is_some(),
            "the module goes with the bridge"
        );
        assert!(
            recv_until(&rx, |e| matches!(
                e,
                AcqEvent::Device(DeviceState::Searching)
            ))
            .is_some(),
            "the lost bridge is noticed"
        );
        // Commands are still served while the bridge is away.
        let (reply, done) = crossbeam_channel::bounded(1);
        let _ = acq.sender().send(AcqCommand::Identify(Some(reply)));
        assert_eq!(
            done.recv_timeout(Duration::from_secs(1)),
            Ok(Err(AcqError::NotConnected))
        );

        gone.store(false, Ordering::Relaxed);
        assert!(
            io_until(&rx, |_| true).is_some(),
            "found again after the reconnect"
        );
        // Between measurements again, input C read every 25 ms: a command
        // does not wait behind it.
        assert!(recv_until(&rx, |e| matches!(e, AcqEvent::Reading(_))).is_some());
        let started = Instant::now();
        acq.shutdown(Duration::from_secs(2));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "shutdown served"
        );
    }
}
