//! The hub thread: receives readings and device state from the acquisition
//! thread and fans them out to the database, alert engine, MQTT broker and
//! the front end (through its `Observer`). A single consumer keeps ordering
//! simple.

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select, tick};
use tower_bridge_core::acquisition::{AcqCommand, AcqEvent};
use tower_bridge_core::alerts::{ActiveAlert, AlertEngine, AlertEvent, Watched};
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::lcd::{InputEvent, LcdInfo};
use tower_bridge_core::model::{Action, DeviceState, EventRecord, Reading, SensorSource, altitude};
use tower_bridge_core::mqtt::{self, ClientConfig, LinkEvent, MqttCommand, Publisher};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::store::Store;
use tracing::{error, info, warn};

use crate::service::Mode;
use crate::settings::{LcdSettings, Settings};
use crate::state::{MqttState, ServiceState};

const RETENTION_EVERY: Duration = Duration::from_secs(3600);
const DEVICE_LOST_AFTER: Duration = Duration::from_secs(60);

pub enum HubMsg {
    /// Apply initial settings (MQTT, retention) once the service is set up.
    Init,
    SettingsChanged {
        old: Arc<Settings>,
        new: Arc<Settings>,
    },
    Shutdown,
}

/// When to say that the bridge went away and came back.
#[derive(Debug, Default)]
struct Presence {
    /// Since when the bridge is gone (after it had worked).
    lost_since: Option<Instant>,
    /// The time to report it ran out (notified or not).
    lost_reported: bool,
    /// The "disconnected" notification was shown.
    lost_shown: bool,
    was_ready: bool,
}

impl Presence {
    /// A new device state; returns whether to announce the bridge is back.
    fn device(&mut self, d: &DeviceState, now: Instant) -> bool {
        match d {
            DeviceState::Ready { .. } => {
                let back = self.lost_shown;
                *self = Presence {
                    was_ready: true,
                    ..Presence::default()
                };
                back
            }
            // The bridge is there and only the sensors are missing: not a
            // disconnect. A shown "disconnected" waits for the sensors.
            DeviceState::NoModule { .. } => {
                self.lost_since = None;
                self.lost_reported = self.lost_shown;
                false
            }
            DeviceState::Searching | DeviceState::Error { .. } => {
                if self.was_ready && self.lost_since.is_none() && !self.lost_reported {
                    self.lost_since = Some(now);
                }
                false
            }
        }
    }

    /// Returns whether to announce that the bridge is gone (only when
    /// `notify` is on; "back" is then announced too, and only then).
    fn tick(&mut self, now: Instant, notify: bool) -> bool {
        match self.lost_since {
            Some(since)
                if !self.lost_reported && now.duration_since(since) >= DEVICE_LOST_AFTER =>
            {
                self.lost_reported = true;
                self.lost_shown = notify;
                notify
            }
            _ => false,
        }
    }
}

/// The connection to the user's MQTT broker.
struct MqttClient {
    config: ClientConfig,
    prefix: String,
    address: String,
    publisher: Publisher,
    /// News of this connection only (an old one's cannot get mixed in).
    events: Receiver<LinkEvent>,
    connected: bool,
}

struct Hub {
    state: Arc<ServiceState>,
    store: Option<Store>,
    engine: AlertEngine,
    /// The MQTT broker connection, replaced whenever its settings change.
    mqtt: Option<MqttClient>,
    /// Where the broker delivers relay commands.
    mqtt_commands: Sender<MqttCommand>,
    last_retention: Option<Instant>,
    presence: Presence,
    /// What the acquisition was last told about the LED's alert signal.
    led_signal: bool,
}

/// Whether the LCD Module's LED should blink for an alert: only when the
/// service runs in full (a short command would leave the LED blinking with
/// nobody to keep the alerts up to date), the setting is on, and an alert is
/// active and not acknowledged (`alerts` are those).
fn led_signal(mode: Mode, lcd: &LcdSettings, alerts: &[ActiveAlert]) -> bool {
    mode == Mode::Full && lcd.led_alert && !alerts.is_empty()
}

/// The series measured from `sources`: each metric of a channel, and of
/// each further sensor on one.
fn watched(sources: &[SensorSource]) -> Vec<Watched> {
    sources
        .iter()
        .map(|s| (s.metric, s.channel, s.series().map(str::to_string)))
        .collect()
}

pub fn spawn(
    state: Arc<ServiceState>,
    acq_rx: Receiver<AcqEvent>,
    hub_rx: Receiver<HubMsg>,
    store: Option<Store>,
    mqtt_commands: Sender<MqttCommand>,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("hub".into())
        .spawn(move || {
            let engine = AlertEngine::new(state.settings().alerts.clone());
            let mut hub = Hub {
                state,
                store,
                engine,
                mqtt: None,
                mqtt_commands,
                last_retention: None,
                presence: Presence::default(),
                led_signal: false,
            };
            // A panic must not silently end storage, alerts and MQTT while
            // the front end looks alive.
            let mut panics = 0u32;
            loop {
                let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    // After a panic: connect MQTT again (its client went with
                    // the panic) and refresh what the front end shows. Not
                    // forever, should that panic itself.
                    if (1..=3).contains(&panics) {
                        hub.on_init();
                    }
                    hub.run(&acq_rx, &hub_rx);
                }));
                if run.is_ok() {
                    break;
                }
                panics += 1;
                tracing::error!("hub thread panicked; restarting");
                hub.mqtt = None;
                hub.set_mqtt_state(MqttState::Disabled);
                std::thread::sleep(Duration::from_secs(1));
            }
        })
}

impl Hub {
    fn run(&mut self, acq_rx: &Receiver<AcqEvent>, hub_rx: &Receiver<HubMsg>) {
        let ticker = tick(Duration::from_secs(5));
        let mut stopping = false;
        loop {
            let link_events = self
                .mqtt
                .as_ref()
                .map_or_else(crossbeam_channel::never, |e| e.events.clone());
            select! {
                recv(link_events) -> ev => {
                    if let Ok(ev) = ev {
                        self.on_link_event(ev);
                    }
                },
                recv(acq_rx) -> ev => match ev {
                    Ok(AcqEvent::Reading(r)) => self.on_reading(r),
                    Ok(AcqEvent::Device(d)) => self.on_device(d),
                    Ok(AcqEvent::Relay(r)) => self.on_relay(r),
                    Ok(AcqEvent::Nfc(n)) => self.on_nfc(n),
                    Ok(AcqEvent::Gps(g)) => self.on_gps(g),
                    Ok(AcqEvent::Lcd(l)) => self.on_lcd(l),
                    Ok(AcqEvent::Input(i)) => self.on_input(i),
                    Err(_) => break,
                },
                recv(hub_rx) -> msg => match msg {
                    Ok(HubMsg::Init) => self.on_init(),
                    Ok(HubMsg::SettingsChanged { old, new }) => self.on_settings(&old, &new),
                    Ok(HubMsg::Shutdown) => {
                        stopping = true;
                        break;
                    }
                    Err(_) => break,
                },
                recv(ticker) -> _ => self.on_tick(),
            }
        }
        // The acquisition stops after the hub and switches a running relay
        // pulse back: the broker hears of it, or a retained state would say
        // the relay is still switched over. Only the relay, and not the
        // front end, which may be waiting for this thread (the app stops on
        // its main thread); the acquisition's last "not watched" events are
        // no news.
        if stopping {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while let Ok(ev) = acq_rx.recv_deadline(deadline) {
                if let AcqEvent::Relay(Some(relay)) = ev {
                    *self.state.relay.write() = Some(relay);
                    self.publish_relay();
                }
            }
        }
        // A goodbye skips the broker's last will: say "offline" ourselves and
        // give the client a moment to send it.
        if self.mqtt.as_ref().is_some_and(|e| e.connected) {
            self.stop_mqtt();
            std::thread::sleep(Duration::from_millis(300));
        }
        info!("hub stopped");
    }

    fn refresh(&self) {
        self.state.observer().refresh(&self.state);
    }

    fn on_init(&mut self) {
        let settings = self.state.settings();
        self.apply_mqtt(&settings);
        self.run_retention(&settings);
        self.refresh();
    }

    fn on_reading(&mut self, mut r: Reading) {
        let settings = self.state.settings();
        r.altitude = r
            .values
            .pressure
            .map(|p| altitude(p, settings.sea_level_pressure_pa));

        if let Some(store) = self.store.as_mut()
            && let Err(e) = store.insert(&r)
        {
            error!("cannot store reading: {e}");
        }

        let events = self
            .engine
            .evaluate_series(r.ts, r.channel, r.sensor.as_deref(), &r.values);
        for ev in &events {
            self.on_alert(ev);
        }
        // Also while alerts stay active: their values follow the readings.
        self.publish_active_alerts();

        let sources = self.state.device.read().sources().to_vec();
        if let Some(publisher) = self.publisher()
            && let Err(e) = publisher.publish_reading(&r, &sources)
        {
            warn!("MQTT publish failed: {e}");
        }

        self.state.set_latest(r.clone());
        self.refresh();
        self.state.observer().reading(&self.state, &r);
    }

    fn on_alert(&mut self, ev: &AlertEvent) {
        if let Some(store) = self.store.as_mut()
            && let Err(e) = store.log_alert(ev)
        {
            error!("cannot log alert: {e}");
        }
        self.state.observer().alert(&self.state, ev);
    }

    /// Store and announce the active alerts when they changed.
    fn publish_active_alerts(&mut self) {
        let active = self.engine.active();
        if *self.state.alerts.read() == active {
            return;
        }
        *self.state.alerts.write() = active.clone();
        self.state.observer().alerts_active(&self.state, &active);
        self.signal_alerts_on_led();
    }

    /// Tell the acquisition whether the LED is to signal an alert, when that
    /// changed. It keeps the wish for a module that is not there yet. The
    /// active alerts change with every reading (their values do), the signal
    /// only when the first alert starts or the last one ends (or is
    /// acknowledged).
    fn signal_alerts_on_led(&mut self) {
        let open = self.engine.unacknowledged();
        let on = led_signal(self.state.mode, &self.state.settings().lcd, &open);
        if on != self.led_signal {
            self.led_signal = on;
            let _ = self.state.acq_tx.send(AcqCommand::SetLedSignal(on));
        }
    }

    fn on_device(&mut self, d: DeviceState) {
        let back = self.presence.device(&d, Instant::now());
        // A metric no longer measured on a channel (a sensor gone, or the
        // last module unplugged) has no current value, alert or MQTT topic
        // any more. While the bridge itself is away nothing is known.
        let sources = match &d {
            DeviceState::Ready { sources, .. } => Some(sources.as_slice()),
            DeviceState::NoModule { .. } => Some(&[][..]),
            _ => None,
        };
        if let Some(sources) = sources {
            let measured = watched(sources);
            self.state.latest.write().retain(|r| {
                measured
                    .iter()
                    .any(|(_, c, sensor)| *c == r.channel && *sensor == r.sensor)
            });
            if self.engine.retain_sources(&measured) {
                self.publish_active_alerts();
            }
            if let Some(publisher) = self.publisher()
                && let Err(e) = publisher.retain_sources(sources)
            {
                warn!("MQTT publish failed: {e}");
            }
            // Which module carries which sensor from now on, for exports.
            if let Some(store) = self.store.as_mut()
                && let Err(e) =
                    store.log_sources(tower_bridge_core::acquisition::unix_ms(), sources)
            {
                error!("cannot log the sensors: {e}");
            }
        }
        *self.state.device.write() = d.clone();
        if back {
            self.state.observer().bridge_back(&self.state);
        }
        self.refresh();
        self.state.observer().device(&self.state, &d);
    }

    fn on_relay(&mut self, relay: Option<RelayInfo>) {
        *self.state.relay.write() = relay;
        self.publish_relay();
        self.state.observer().relay(&self.state, relay.as_ref());
    }

    fn on_nfc(&mut self, nfc: Option<NfcInfo>) {
        *self.state.nfc.write() = nfc.clone();
        self.state.observer().nfc(&self.state, nfc.as_ref());
    }

    fn on_gps(&mut self, gps: Option<GpsInfo>) {
        *self.state.gps.write() = gps.clone();
        self.publish_gps();
        self.state.observer().gps(&self.state, gps.as_ref());
    }

    fn on_lcd(&mut self, lcd: Option<LcdInfo>) {
        *self.state.lcd.write() = lcd;
        self.state.observer().lcd(&self.state, lcd.as_ref());
    }

    /// A button, gesture or proximity change of the LCD Module: run the
    /// action set for it, log and store the event. It is a physical input set
    /// up here, so `allow_control` does not apply. A short command only reads,
    /// and does nothing with it.
    fn on_input(&mut self, ev: InputEvent) {
        if self.state.mode != Mode::Full {
            return;
        }
        let action = self
            .state
            .settings()
            .lcd
            .actions
            .for_event(ev.input, ev.event);
        info!(
            "LCD Module channel {}: {} {}, action {}",
            ev.channel,
            ev.input.as_str(),
            ev.event.as_str(),
            action.as_str()
        );
        self.run_action(action);
        let record = EventRecord {
            ts: ev.ts,
            channel: ev.channel,
            input: ev.input,
            event: ev.event,
            action,
        };
        if let Some(store) = self.store.as_mut()
            && let Err(e) = store.log_event(&record)
        {
            error!("cannot log input event: {e}");
        }
        // Only while connected: an event during an outage is lost, on purpose.
        if let Some(publisher) = self.publisher()
            && let Err(e) = publisher.publish_event(&ev)
        {
            warn!("MQTT publish failed: {e}");
        }
    }

    fn run_action(&mut self, action: Action) {
        let command = match action {
            Action::None | Action::Mark => return,
            Action::AcknowledgeAlerts => {
                self.engine.acknowledge_all();
                self.signal_alerts_on_led();
                return;
            }
            Action::RelayTrue => AcqCommand::SetRelay(true, None),
            Action::RelayFalse => AcqCommand::SetRelay(false, None),
            Action::RelayPulseTrue | Action::RelayPulseFalse => AcqCommand::PulseRelay {
                state: Some(action == Action::RelayPulseTrue),
                duration: Duration::from_millis(self.state.settings().relay.pulse_duration_ms),
                reply: None,
            },
        };
        if self.state.relay.read().is_none() {
            mqtt::warn_rarely(&format!(
                "no Relay Module: the action {} of an LCD Module input is skipped",
                action.as_str()
            ));
            return;
        }
        let _ = self.state.acq_tx.send(command);
    }

    fn publish_gps(&mut self) {
        let gps = self.state.gps.read().clone();
        if let Some(publisher) = self.publisher()
            && let Err(e) = publisher.publish_gps(gps.as_ref())
        {
            warn!("MQTT publish failed: {e}");
        }
    }

    fn publish_relay(&mut self) {
        let relay = *self.state.relay.read();
        if let Some(publisher) = self.publisher()
            && let Err(e) = publisher.publish_relay(relay.as_ref())
        {
            warn!("MQTT publish failed: {e}");
        }
    }

    /// Where readings go now: the MQTT broker, while connected.
    fn publisher(&mut self) -> Option<&mut Publisher> {
        match &mut self.mqtt {
            Some(c) if c.connected => Some(&mut c.publisher),
            _ => None,
        }
    }

    /// Everything current, after (re)connecting or a prefix change: the
    /// broker may have lost the retained values.
    fn republish(&mut self) {
        let latest = self.state.latest.read().clone();
        // Sensors that left while the broker was away keep no topics.
        let measured: Option<Vec<SensorSource>> = match &*self.state.device.read() {
            DeviceState::Ready { sources, .. } => Some(sources.clone()),
            DeviceState::NoModule { .. } => Some(Vec::new()),
            _ => None,
        };
        if let Some(publisher) = self.publisher() {
            let mut result = publisher.publish_status(true);
            if let Some(measured) = &measured {
                result = result.and(publisher.retain_sources(measured));
            }
            let sources = measured.as_deref().unwrap_or_default();
            for r in &latest {
                result = result.and(publisher.publish_reading(r, sources));
            }
            if let Err(e) = result {
                warn!("MQTT publish failed: {e}");
            }
        }
        self.publish_relay();
        self.publish_gps();
    }

    fn on_link_event(&mut self, ev: LinkEvent) {
        let Some(client) = self.mqtt.as_mut() else {
            return;
        };
        let address = client.address.clone();
        match ev {
            LinkEvent::Connected => {
                client.connected = true;
                self.set_mqtt_state(MqttState::Connected { address });
                self.republish();
            }
            LinkEvent::Disconnected(error) => {
                client.connected = false;
                self.set_mqtt_state(MqttState::Connecting {
                    address,
                    error: Some(error),
                });
            }
        }
    }

    /// Disconnect from the MQTT broker, saying goodbye.
    fn stop_mqtt(&mut self) {
        if let Some(mut e) = self.mqtt.take()
            && e.connected
            && let Err(err) = e.publisher.publish_status(false)
        {
            warn!("MQTT publish failed: {err}");
        }
    }

    fn start_mqtt(&mut self, config: ClientConfig, prefix: &str) {
        let address = format!("{}:{}", config.host, config.port);
        let (tx, events) = crossbeam_channel::unbounded();
        match mqtt::connect(&config, prefix, self.mqtt_commands.clone(), tx) {
            Ok(publisher) => {
                self.mqtt = Some(MqttClient {
                    config,
                    prefix: mqtt::sanitize_prefix(prefix),
                    address: address.clone(),
                    publisher,
                    events,
                    connected: false,
                });
                self.set_mqtt_state(MqttState::Connecting {
                    address,
                    error: None,
                });
            }
            Err(e) => {
                warn!("{e}");
                self.set_mqtt_state(MqttState::Error {
                    message: e.to_string(),
                });
            }
        }
    }

    fn on_tick(&mut self) {
        let settings = self.state.settings();
        if self
            .presence
            .tick(Instant::now(), settings.notify_device_lost)
        {
            self.state.observer().bridge_lost(&self.state);
        }
        if self
            .last_retention
            .is_none_or(|t| t.elapsed() >= RETENTION_EVERY)
        {
            self.run_retention(&settings);
        }
        // Readings that stop coming send no event: summaries notice them
        // getting old here.
        self.refresh();
    }

    fn run_retention(&mut self, settings: &Settings) {
        self.last_retention = Some(Instant::now());
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let cutoff = tower_bridge_core::acquisition::unix_ms()
            - i64::from(settings.retention_days) * 86_400_000;
        match store.purge_older_than(cutoff) {
            Ok(0) => {}
            Ok(n) => info!("retention: deleted {n} old readings"),
            Err(e) => warn!("retention failed: {e}"),
        }
    }

    fn on_settings(&mut self, old: &Settings, new: &Settings) {
        if old.alerts != new.alerts {
            self.engine.set_rules(new.alerts.clone());
            let active = self.engine.active();
            *self.state.alerts.write() = active.clone();
            self.state.observer().alerts_active(&self.state, &active);
        }
        if old.alerts != new.alerts || old.lcd != new.lcd {
            self.signal_alerts_on_led();
        }
        if old.retention_days != new.retention_days {
            self.run_retention(new);
        }
        if old.mqtt != new.mqtt {
            self.apply_mqtt(new);
        }
        if old.sea_level_pressure_pa != new.sea_level_pressure_pa {
            // Recompute the altitude of the latest readings.
            let latest = {
                let mut guard = self.state.latest.write();
                for r in guard.iter_mut() {
                    r.altitude = r
                        .values
                        .pressure
                        .map(|p| altitude(p, new.sea_level_pressure_pa));
                }
                guard.clone()
            };
            for r in latest {
                self.state.observer().reading(&self.state, &r);
            }
        }
        self.refresh();
    }

    fn set_mqtt_state(&self, s: MqttState) {
        *self.state.mqtt.write() = s.clone();
        self.refresh();
        self.state.observer().mqtt(&self.state, &s);
    }

    fn apply_mqtt(&mut self, settings: &Settings) {
        let m = &settings.mqtt;
        if !m.enabled || self.state.mode != Mode::Full {
            self.stop_mqtt();
            self.set_mqtt_state(MqttState::Disabled);
            return;
        }
        let Some(config) = m.client_config() else {
            self.stop_mqtt();
            // Front ends translate this code.
            self.set_mqtt_state(MqttState::Error {
                message: "no_host".into(),
            });
            return;
        };
        let prefix = mqtt::sanitize_prefix(&m.topic_prefix);
        if self
            .mqtt
            .as_ref()
            .is_some_and(|c| c.config == config && c.prefix == prefix)
        {
            return;
        }
        // A prefix change moves the topics: clear the old ones.
        if let Some(c) = self.mqtt.as_mut()
            && c.connected
            && c.prefix != prefix
            && let Err(e) = c.publisher.clear_all()
        {
            warn!("MQTT publish failed: {e}");
        }
        self.stop_mqtt();
        self.start_mqtt(config, &prefix);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tower_bridge_core::alerts::Bound;
    use tower_bridge_core::lcd::{Input, InputEvent, InputKind};
    use tower_bridge_core::model::{
        Action, Backend, DeviceErrorKind, DeviceInfo, EventRecord, Metric,
    };

    use super::*;
    use crate::settings::LcdSettings;

    fn active_alert() -> ActiveAlert {
        ActiveAlert {
            metric: Metric::Temperature,
            channel: 0,
            sensor: None,
            bound: Bound::High,
            since: 0,
            threshold: 25.0,
            value: 26.0,
        }
    }

    fn info() -> DeviceInfo {
        DeviceInfo {
            backend: Backend::Hid,
            serial: "SN".into(),
            path: "p".into(),
            chip: None,
            bridges_connected: 1,
        }
    }

    fn ready() -> DeviceState {
        DeviceState::Ready {
            device: info(),
            sources: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn gone() -> DeviceState {
        DeviceState::Error {
            kind: DeviceErrorKind::NotFound,
            message: String::new(),
        }
    }

    #[test]
    fn a_lost_bridge_is_reported_after_a_minute_and_its_return_too() {
        let t0 = Instant::now();
        let mut p = Presence::default();
        assert!(!p.device(&ready(), t0));
        assert!(!p.device(&gone(), t0));
        assert!(!p.tick(t0 + Duration::from_secs(30), true), "too early");
        assert!(p.tick(t0 + DEVICE_LOST_AFTER, true));
        assert!(!p.tick(t0 + DEVICE_LOST_AFTER * 2, true), "once");
        assert!(p.device(&ready(), t0 + DEVICE_LOST_AFTER * 3), "back");
    }

    #[test]
    fn the_return_is_silent_when_the_loss_was_not_announced() {
        let t0 = Instant::now();
        let mut p = Presence::default();
        p.device(&ready(), t0);
        p.device(&gone(), t0);
        assert!(!p.tick(t0 + DEVICE_LOST_AFTER, false), "notifications off");
        assert!(!p.device(&ready(), t0 + DEVICE_LOST_AFTER * 2));
    }

    #[test]
    fn missing_sensors_are_not_a_usb_disconnect() {
        let t0 = Instant::now();
        let mut p = Presence::default();
        p.device(&ready(), t0);
        p.device(&DeviceState::NoModule { device: info() }, t0);
        assert!(!p.tick(t0 + DEVICE_LOST_AFTER * 2, true));
        assert!(!p.device(&ready(), t0 + DEVICE_LOST_AFTER * 3));
    }

    #[test]
    fn a_short_blip_is_not_reported() {
        let t0 = Instant::now();
        let mut p = Presence::default();
        p.device(&ready(), t0);
        p.device(&gone(), t0);
        p.device(&ready(), t0 + Duration::from_secs(5));
        assert!(!p.tick(t0 + DEVICE_LOST_AFTER * 2, true));
    }

    #[test]
    fn nothing_is_reported_before_the_bridge_ever_worked() {
        let t0 = Instant::now();
        let mut p = Presence::default();
        p.device(&gone(), t0);
        assert!(!p.tick(t0 + DEVICE_LOST_AFTER * 2, true));
    }

    #[test]
    fn the_led_signals_active_alerts_only_in_full_mode() {
        let lcd = LcdSettings::default();
        let alerts = [active_alert()];
        assert!(led_signal(Mode::Full, &lcd, &alerts));
        assert!(!led_signal(Mode::Full, &lcd, &[]), "nothing active");
        // A short command must not start a signal nobody keeps up.
        assert!(!led_signal(Mode::Session, &lcd, &alerts));
    }

    #[test]
    fn turning_led_alert_off_stops_the_signal() {
        let lcd = LcdSettings {
            led_alert: false,
            ..LcdSettings::default()
        };
        assert!(!led_signal(Mode::Full, &lcd, &[active_alert()]));
    }

    /// A hub with the alert on temperature above 25 and a channel to see what
    /// it tells the acquisition.
    fn hub_with_temperature_alert() -> (Hub, Receiver<AcqCommand>) {
        let mut settings = Settings::default();
        settings.alerts.temperature = tower_bridge_core::alerts::AlertRule {
            enabled: true,
            min: None,
            max: Some(25.0),
            ..Default::default()
        };
        hub_with(settings, Mode::Full)
    }

    fn hub_with(settings: Settings, mode: Mode) -> (Hub, Receiver<AcqCommand>) {
        let (acq_tx, acq_rx) = crossbeam_channel::unbounded();
        let (hub_tx, _hub_rx) = crossbeam_channel::unbounded();
        let engine = AlertEngine::new(settings.alerts.clone());
        let state = Arc::new_cyclic(|me| ServiceState {
            settings: parking_lot::RwLock::new(Arc::new(settings)),
            settings_lock: parking_lot::Mutex::new(()),
            latest: parking_lot::RwLock::new(Vec::new()),
            device: parking_lot::RwLock::new(DeviceState::Searching),
            relay: parking_lot::RwLock::new(None),
            nfc: parking_lot::RwLock::new(None),
            gps: parking_lot::RwLock::new(None),
            lcd: parking_lot::RwLock::new(None),
            alerts: parking_lot::RwLock::new(Vec::new()),
            mqtt: parking_lot::RwLock::new(MqttState::Disabled),
            api: parking_lot::RwLock::new(crate::state::ApiState::Disabled),
            paths: crate::paths::Paths {
                data_dir: std::env::temp_dir(),
                portable: false,
                custom: true,
            },
            mode,
            simulated: true,
            program: "test".into(),
            version: "0".into(),
            acq_tx,
            hub_tx,
            observer: Arc::new(crate::observer::Silent),
            api_server: Default::default(),
            me: me.clone(),
        });
        let (mqtt_commands, _) = crossbeam_channel::unbounded();
        let hub = Hub {
            state,
            store: None,
            engine,
            mqtt: None,
            mqtt_commands,
            last_retention: None,
            presence: Presence::default(),
            led_signal: false,
        };
        (hub, acq_rx)
    }

    fn temperature(ts: i64, celsius: f64) -> Reading {
        Reading {
            ts,
            device: "SN".into(),
            channel: 0,
            sensor: None,
            values: tower_bridge_core::model::Values {
                temperature: Some(celsius),
                ..Default::default()
            },
            altitude: None,
        }
    }

    fn signals(rx: &Receiver<AcqCommand>) -> Vec<bool> {
        rx.try_iter()
            .filter_map(|c| match c {
                AcqCommand::SetLedSignal(on) => Some(on),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_led_signal_is_sent_once_while_an_alert_stays_active() {
        let (mut hub, rx) = hub_with_temperature_alert();
        // Each reading changes the active alert's value, not whether there is one.
        hub.on_reading(temperature(1_000, 26.0));
        hub.on_reading(temperature(2_000, 27.0));
        hub.on_reading(temperature(3_000, 28.0));
        assert_eq!(signals(&rx), vec![true]);
        // Back to normal: told once more.
        hub.on_reading(temperature(4_000, 20.0));
        hub.on_reading(temperature(5_000, 21.0));
        assert_eq!(signals(&rx), vec![false]);
    }

    #[test]
    fn the_led_signals_only_unacknowledged_alerts() {
        let (mut hub, rx) = hub_with_temperature_alert();
        hub.on_reading(temperature(1_000, 26.0));
        assert_eq!(signals(&rx), vec![true]);
        hub.engine.acknowledge_all();
        hub.signal_alerts_on_led();
        assert_eq!(signals(&rx), vec![false]);
        // The alert goes on without a new signal, until it ends and returns.
        hub.on_reading(temperature(2_000, 27.0));
        assert!(signals(&rx).is_empty());
        hub.on_reading(temperature(3_000, 20.0));
        hub.on_reading(temperature(4_000, 28.0));
        assert_eq!(signals(&rx), vec![true]);
    }

    fn click(input: Input, event: InputKind) -> InputEvent {
        InputEvent {
            ts: 5_000,
            channel: 0,
            input,
            event,
        }
    }

    fn with_actions(
        actions: crate::settings::LcdActions,
        mode: Mode,
    ) -> (Hub, Receiver<AcqCommand>) {
        let mut settings = Settings::default();
        settings.lcd.actions = actions;
        let (mut hub, rx) = hub_with(settings, mode);
        hub.store = Store::open_in_memory().ok();
        (hub, rx)
    }

    fn stored(hub: &Hub) -> Vec<EventRecord> {
        let Some(store) = hub.store.as_ref() else {
            panic!("no store");
        };
        tower_bridge_core::store::events(store.conn(), 0, i64::MAX, 100).unwrap_or_default()
    }

    fn relay_module() -> RelayInfo {
        RelayInfo {
            channel: 0,
            address: 0x3B,
            state: None,
            pulse_until: None,
        }
    }

    #[test]
    fn input_events_are_stored_with_their_action() {
        let actions = crate::settings::LcdActions {
            left_click: Action::Mark,
            ..Default::default()
        };
        let (mut hub, _rx) = with_actions(actions, Mode::Full);
        hub.on_input(click(Input::Left, InputKind::Click));
        // A press with no action is an event too.
        hub.on_input(click(Input::Right, InputKind::Hold));
        let events = stored(&hub);
        assert_eq!(events.len(), 2);
        assert_eq!(
            (events[1].input, events[1].event, events[1].action),
            (Input::Left, InputKind::Click, Action::Mark)
        );
        assert_eq!(events[0].action, Action::None);
        assert_eq!(events[1].ts, 5_000);
    }

    #[test]
    fn a_relay_action_sends_the_command() {
        let actions = crate::settings::LcdActions {
            left_click: Action::RelayFalse,
            left_hold: Action::RelayPulseTrue,
            ..Default::default()
        };
        let (mut hub, rx) = with_actions(actions, Mode::Full);
        *hub.state.relay.write() = Some(relay_module());
        hub.on_input(click(Input::Left, InputKind::Click));
        hub.on_input(click(Input::Left, InputKind::Hold));
        let commands: Vec<AcqCommand> = rx.try_iter().collect();
        assert_eq!(commands.len(), 2);
        assert!(matches!(commands[0], AcqCommand::SetRelay(false, None)));
        let pulse = Duration::from_millis(hub.state.settings().relay.pulse_duration_ms);
        assert!(matches!(
            &commands[1],
            AcqCommand::PulseRelay { state: Some(true), duration, reply: None } if *duration == pulse
        ));
    }

    #[test]
    fn a_gesture_action_sends_the_relay_command() {
        let actions = crate::settings::LcdActions {
            gesture_up: Action::RelayTrue,
            gesture_left: Action::RelayPulseFalse,
            near: Action::RelayFalse,
            ..Default::default()
        };
        let (mut hub, rx) = with_actions(actions, Mode::Full);
        *hub.state.relay.write() = Some(relay_module());
        hub.on_input(click(Input::Gesture, InputKind::Up));
        hub.on_input(click(Input::Gesture, InputKind::Left));
        hub.on_input(click(Input::Proximity, InputKind::Near));
        // Far and a gesture without an action do nothing.
        hub.on_input(click(Input::Proximity, InputKind::Far));
        hub.on_input(click(Input::Gesture, InputKind::Right));
        let commands: Vec<AcqCommand> = rx.try_iter().collect();
        assert_eq!(commands.len(), 3, "{commands:?}");
        assert!(matches!(commands[0], AcqCommand::SetRelay(true, None)));
        assert!(matches!(
            commands[1],
            AcqCommand::PulseRelay {
                state: Some(false),
                ..
            }
        ));
        assert!(matches!(commands[2], AcqCommand::SetRelay(false, None)));
        let events = stored(&hub);
        assert_eq!(events.len(), 5, "every event is stored");
        assert_eq!(
            (events[4].input, events[4].event, events[4].action),
            (Input::Gesture, InputKind::Up, Action::RelayTrue)
        );
    }

    #[test]
    fn a_relay_action_without_a_relay_module_only_warns() {
        let actions = crate::settings::LcdActions {
            left_click: Action::RelayTrue,
            ..Default::default()
        };
        let (mut hub, rx) = with_actions(actions, Mode::Full);
        hub.on_input(click(Input::Left, InputKind::Click));
        assert!(rx.try_iter().next().is_none(), "no command without a relay");
        assert_eq!(stored(&hub).len(), 1, "the event is stored with its action");
        assert_eq!(stored(&hub)[0].action, Action::RelayTrue);
    }

    #[test]
    fn acknowledge_action_silences_the_led_signal() {
        let mut settings = Settings::default();
        settings.lcd.actions.right_click = Action::AcknowledgeAlerts;
        settings.alerts.temperature = tower_bridge_core::alerts::AlertRule {
            enabled: true,
            min: None,
            max: Some(25.0),
            ..Default::default()
        };
        let (mut hub, rx) = hub_with(settings, Mode::Full);
        hub.on_reading(temperature(1_000, 26.0));
        assert_eq!(signals(&rx), vec![true]);
        hub.on_input(click(Input::Right, InputKind::Click));
        assert_eq!(signals(&rx), vec![false]);
        assert_eq!(
            hub.state.alerts.read().len(),
            1,
            "the alert is still active"
        );
    }

    #[test]
    fn a_session_does_nothing_with_events() {
        let actions = crate::settings::LcdActions {
            left_click: Action::RelayTrue,
            ..Default::default()
        };
        let (mut hub, rx) = with_actions(actions, Mode::Session);
        *hub.state.relay.write() = Some(relay_module());
        hub.on_input(click(Input::Left, InputKind::Click));
        assert!(rx.try_iter().next().is_none());
        assert!(stored(&hub).is_empty());
    }
}
