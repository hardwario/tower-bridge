//! The hub thread: receives readings and device state from the acquisition
//! thread and fans them out to the database, alert engine, MQTT broker and
//! the front end (through its `Observer`). A single consumer keeps ordering
//! simple.

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select, tick};
use tower_bridge_core::acquisition::AcqEvent;
use tower_bridge_core::alerts::{AlertEngine, AlertEvent, Watched};
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{DeviceState, Reading, SensorSource, altitude};
use tower_bridge_core::mqtt::{self, ClientConfig, LinkEvent, MqttCommand, Publisher};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::store::Store;
use tracing::{error, info, warn};

use crate::service::Mode;
use crate::settings::Settings;
use crate::state::{MqttState, ServiceState};

const RETENTION_EVERY: Duration = Duration::from_secs(3600);
const DEVICE_LOST_AFTER: Duration = Duration::from_secs(60);
/// How long after the bridge first answered a GPS Module that has not shown
/// is taken as absent: it is reported only once its receiver acknowledges the
/// setup, which takes a second or so, in at most five tries 5 s apart.
const GPS_ABSENT_AFTER: Duration = Duration::from_secs(60);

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

/// What is known of the optional modules whose topics the broker may still
/// hold from the last run. A relay or a GPS Module that is not there sends no
/// event, so "absent" has to be concluded, and only once the bridge has had
/// the chance to show them: clearing a stored topic before that would wipe a
/// module that is only slow to appear.
#[derive(Debug, Default)]
struct Modules {
    /// When the bridge first answered, with sensors or without (the relay is
    /// looked for before the first detection).
    probed: Option<Instant>,
    /// The relay is known to be there or absent.
    relay: bool,
    /// The GPS Module is known to be there or, a minute after the bridge
    /// answered, absent.
    gps: bool,
}

impl Modules {
    /// A new device state; returns whether it is the first answer of the
    /// bridge, after which a missing relay is known to be missing.
    fn device(&mut self, d: &DeviceState, now: Instant) -> bool {
        match d {
            DeviceState::Ready { .. } | DeviceState::NoModule { .. } if self.probed.is_none() => {
                self.probed = Some(now);
                self.relay = true;
                true
            }
            // The bridge is gone: a receiver that has not reported yet has had
            // no minute to do it in, which starts over when the bridge is back.
            DeviceState::Searching | DeviceState::Error { .. } => {
                if !self.gps {
                    self.probed = None;
                }
                false
            }
            _ => false,
        }
    }

    /// Returns whether a GPS Module that has not shown by now is taken as
    /// absent (once).
    fn tick(&mut self, now: Instant) -> bool {
        let due = !self.gps
            && self
                .probed
                .is_some_and(|t| now.duration_since(t) >= GPS_ABSENT_AFTER);
        if due {
            self.gps = true;
        }
        due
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
    modules: Modules,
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
                modules: Modules::default(),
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
    fn publish_active_alerts(&self) {
        let active = self.engine.active();
        if *self.state.alerts.read() == active {
            return;
        }
        *self.state.alerts.write() = active.clone();
        self.state.observer().alerts_active(&self.state, &active);
    }

    fn on_device(&mut self, d: DeviceState) {
        let now = Instant::now();
        let back = self.presence.device(&d, now);
        let first_answer = self.modules.device(&d, now);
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
        // The relay, if there is one, has been reported by now: a stored
        // relay topic for a relay that is not there can go.
        if first_answer {
            self.publish_relay();
        }
        if back {
            self.state.observer().bridge_back(&self.state);
        }
        self.refresh();
        self.state.observer().device(&self.state, &d);
    }

    fn on_relay(&mut self, relay: Option<RelayInfo>) {
        *self.state.relay.write() = relay;
        self.modules.relay = true;
        self.publish_relay();
        self.state.observer().relay(&self.state, relay.as_ref());
    }

    fn on_nfc(&mut self, nfc: Option<NfcInfo>) {
        *self.state.nfc.write() = nfc.clone();
        self.state.observer().nfc(&self.state, nfc.as_ref());
    }

    fn on_gps(&mut self, gps: Option<GpsInfo>) {
        *self.state.gps.write() = gps.clone();
        self.modules.gps = true;
        self.publish_gps();
        self.state.observer().gps(&self.state, gps.as_ref());
    }

    fn publish_gps(&mut self) {
        let gps = self.state.gps.read().clone();
        // No module and no word yet whether there will be one: the topics of
        // the last run stay.
        if gps.is_none() && !self.modules.gps {
            return;
        }
        if let Some(publisher) = self.publisher()
            && let Err(e) = publisher.publish_gps(gps.as_ref())
        {
            warn!("MQTT publish failed: {e}");
        }
    }

    fn publish_relay(&mut self) {
        let relay = *self.state.relay.read();
        if relay.is_none() && !self.modules.relay {
            return;
        }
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
        // The topics of the last run, so that those of sensors, a relay or a
        // GPS Module gone since can be cleared.
        let topics_file = self.state.paths.data_dir.join(mqtt::TOPICS_FILE);
        match mqtt::connect(
            &config,
            prefix,
            Some(topics_file),
            self.mqtt_commands.clone(),
            tx,
        ) {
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
        // A GPS Module that has not shown a minute after the bridge answered.
        if self.modules.tick(Instant::now()) {
            self.publish_gps();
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

    use tower_bridge_core::model::{Backend, DeviceErrorKind, DeviceInfo};

    use super::*;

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
    fn nothing_is_known_before_the_bridge_answers() {
        let t0 = Instant::now();
        let mut m = Modules::default();
        assert!(!m.device(&gone(), t0), "an error says nothing");
        assert!(!m.device(&DeviceState::Searching, t0));
        assert!(!m.relay, "a stored relay topic must wait");
        assert!(!m.tick(t0 + GPS_ABSENT_AFTER * 10), "no probe, no wait");
        assert!(!m.gps);
    }

    #[test]
    fn a_missing_relay_is_known_once_the_bridge_answers() {
        let t0 = Instant::now();
        let mut m = Modules::default();
        assert!(m.device(&ready(), t0));
        assert!(m.relay);
        assert!(
            !m.device(&ready(), t0 + Duration::from_secs(2)),
            "only once"
        );
        // With no sensor at all the bridge has answered too.
        let mut m = Modules::default();
        assert!(m.device(&DeviceState::NoModule { device: info() }, t0));
        assert!(m.relay);
    }

    #[test]
    fn a_missing_gps_module_is_known_a_minute_later() {
        let t0 = Instant::now();
        let mut m = Modules::default();
        m.device(&ready(), t0);
        assert!(!m.gps);
        assert!(!m.tick(t0 + GPS_ABSENT_AFTER - Duration::from_secs(1)));
        assert!(m.tick(t0 + GPS_ABSENT_AFTER));
        assert!(m.gps);
        assert!(!m.tick(t0 + GPS_ABSENT_AFTER * 2), "once");
    }

    #[test]
    fn the_minute_for_a_gps_module_starts_over_when_the_bridge_is_lost() {
        let t0 = Instant::now();
        let mut m = Modules::default();
        m.device(&ready(), t0);
        // Unplugged ten seconds in, plugged in again after the minute: the
        // receiver has had no minute to report in.
        m.device(&gone(), t0 + Duration::from_secs(10));
        assert!(!m.tick(t0 + GPS_ABSENT_AFTER), "the bridge was away");
        let back = t0 + Duration::from_secs(100);
        m.device(&ready(), back);
        assert!(!m.tick(back + GPS_ABSENT_AFTER - Duration::from_secs(1)));
        assert!(m.tick(back + GPS_ABSENT_AFTER));
        // Once taken as absent it stays so across a loss.
        m.device(&gone(), back + GPS_ABSENT_AFTER * 2);
        assert!(!m.tick(back + GPS_ABSENT_AFTER * 4));
    }

    #[test]
    fn a_reported_gps_module_needs_no_wait() {
        let t0 = Instant::now();
        let mut m = Modules::default();
        m.device(&ready(), t0);
        // The receiver answered: the module is known, there is nothing to
        // take as absent.
        m.gps = true;
        assert!(!m.tick(t0 + GPS_ABSENT_AFTER * 2));
    }
}
