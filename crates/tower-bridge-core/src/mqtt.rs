//! MQTT: a client connection to the user's broker (Mosquitto, Home
//! Assistant, ...) and the publisher that feeds it.
//!
//! Readings go out as retained QoS 0 messages under a configurable prefix
//! (default `tower`); the client reconnects by itself. The last level is the
//! I2C channel of the sensor, so sensors on both channels can be told apart:
//!
//! ```text
//! tower/temperature/0    °C
//! tower/humidity/0       %RH
//! tower/illuminance/0    lux
//! tower/pressure/0       Pa
//! tower/altitude/0       m
//! tower/co2/0            ppm (TOWER CO2 Module)
//! tower/voc/0            ppb TVOC (TOWER VOC-LP Tag)
//! tower/relay/0          true | false | null (unknown); Relay Module, when present
//! tower/gps/0/latitude   degrees (WGS 84); also longitude, altitude (m) and
//!                        satellites; GPS Module, when present
//! tower/io/0/vdd         true | false: supply on terminal VDD (Sensor Module
//!                        R1.1, which alone can switch it)
//! tower/io/0/a           off | 4k7 | 56r: pull-up on terminal A; also b
//! tower/io/0/c           true | false: input C, logic 1 is true; only while
//!                        reading it is turned on and works
//! tower/status           online | offline (also the client's last will)
//! ```
//!
//! Every sensor also publishes its values one level down, named by its part
//! and address (see [`crate::model::sensor_id`]), so several sensors of the
//! same metric on one channel can be told apart: a Humidity Tag next to a
//! Climate Module R2 on channel 0 publishes on `tower/humidity/0/sht20-40`,
//! the Climate Module on `tower/humidity/0/sht30-45` and, as the channel's
//! primary source, on `tower/humidity/0` as before (see
//! [`crate::model::SensorSource::primary`]). `tower/humidity/0/+` follows
//! every humidity sensor on channel 0.
//!
//! Commands for the Relay Module and the Sensor Module's outputs are accepted
//! on (messages with the retain flag are ignored, so a stored command never
//! fires later):
//!
//! ```text
//! tower/relay/0/set      true | false
//! tower/relay/0/pulse    empty, a duration in ms, true | false, or
//!                        {"state": false, "duration_ms": 2000}
//! tower/io/0/vdd/set     true | false (R1.1)
//! tower/io/0/a/set       off | 4k7 | 56r, in any case; also b
//! ```
//!
//! Input C cannot be set; its topic has no `/set`. The outputs keep their
//! state when the app stops (they are not a pulse), and so do their retained
//! topics on the broker, as the relay's do.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use tracing::{info, warn};

use crate::gps::GpsInfo;
use crate::model::{Metric, Reading, SensorSource};
use crate::relay::{RelayInfo, parse_state, pulse_from_ms};
use crate::sensor_module::{InputStatus, IoChange, Pull, SensorModuleInfo};

pub const DEFAULT_PREFIX: &str = "tower";

#[derive(Debug, thiserror::Error)]
pub enum MqttError {
    #[error("MQTT client failed: {0}")]
    Link(String),
    #[error("cannot start the MQTT thread: {0}")]
    Spawn(#[from] std::io::Error),
}

/// A command received over MQTT, for the relay or the Sensor Module on
/// `channel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MqttCommand {
    SetRelay {
        channel: u8,
        state: bool,
    },
    /// Missing fields take the app's defaults.
    PulseRelay {
        channel: u8,
        state: Option<bool>,
        duration: Option<Duration>,
    },
    /// Outputs of the Sensor Module; what `change` leaves out stays.
    SetIo {
        channel: u8,
        change: IoChange,
    },
}

impl MqttCommand {
    pub fn channel(&self) -> u8 {
        match self {
            MqttCommand::SetRelay { channel, .. }
            | MqttCommand::PulseRelay { channel, .. }
            | MqttCommand::SetIo { channel, .. } => *channel,
        }
    }
}

/// Parse a message on `<prefix>/relay/<channel>/set`,
/// `<prefix>/relay/<channel>/pulse` or
/// `<prefix>/io/<channel>/<vdd|a|b>/set`. `None` for other topics.
pub fn parse_command(
    prefix: &str,
    topic: &str,
    payload: &[u8],
) -> Option<Result<MqttCommand, String>> {
    let rest = topic.strip_prefix(prefix)?;
    let text = String::from_utf8_lossy(payload);
    let text = text.trim();
    match rest.strip_prefix("/relay/") {
        Some(rest) => parse_relay_command(rest, text),
        None => parse_io_command(rest.strip_prefix("/io/")?, text),
    }
}

fn parse_channel(channel: &str) -> Result<u8, String> {
    channel
        .parse()
        .map_err(|_| format!("{channel:?} is not an I2C channel number"))
}

fn parse_relay_command(rest: &str, text: &str) -> Option<Result<MqttCommand, String>> {
    let (channel, action) = rest.split_once('/')?;
    let word = text.trim_matches('"');
    let channel = match parse_channel(channel) {
        Ok(channel) => channel,
        Err(e) => return Some(Err(e)),
    };
    Some(match action {
        "set" => parse_state(word)
            .map(|state| MqttCommand::SetRelay { channel, state })
            .ok_or_else(|| format!("expected true or false, got {text:?}")),
        "pulse" => parse_pulse(channel, text),
        _ => return None,
    })
}

/// `rest` is what follows `<prefix>/io/`: `<channel>/<terminal>/set`.
fn parse_io_command(rest: &str, text: &str) -> Option<Result<MqttCommand, String>> {
    let (channel, rest) = rest.split_once('/')?;
    let (terminal, action) = rest.split_once('/')?;
    if action != "set" {
        return None;
    }
    let word = text.trim_matches('"');
    let channel = match parse_channel(channel) {
        Ok(channel) => channel,
        Err(e) => return Some(Err(e)),
    };
    let pull =
        || Pull::parse(word).ok_or_else(|| format!("expected off, 4k7 or 56r, got {text:?}"));
    let change = match terminal {
        "vdd" => parse_state(word)
            .map(|on| IoChange {
                vdd: Some(on),
                ..IoChange::default()
            })
            .ok_or_else(|| format!("expected true or false, got {text:?}")),
        "a" => pull().map(|pull| IoChange {
            a: Some(pull),
            ..IoChange::default()
        }),
        "b" => pull().map(|pull| IoChange {
            b: Some(pull),
            ..IoChange::default()
        }),
        "c" => Err("terminal C is an input, it cannot be set".to_string()),
        other => Err(format!("unknown terminal {other:?}; use vdd, a or b")),
    };
    Some(change.map(|change| MqttCommand::SetIo { channel, change }))
}

fn parse_pulse(channel: u8, text: &str) -> Result<MqttCommand, String> {
    let pulse = |state, ms: Option<f64>| {
        let duration = match ms {
            Some(ms) => Some(pulse_from_ms(ms).ok_or_else(|| {
                "the duration must be a positive number of milliseconds".to_string()
            })?),
            None => None,
        };
        Ok(MqttCommand::PulseRelay {
            channel,
            state,
            duration,
        })
    };
    if text.is_empty() {
        return pulse(None, None);
    }
    if let Some(state) = parse_state(text.trim_matches('"')) {
        return pulse(Some(state), None);
    }
    if let Ok(ms) = text.parse::<f64>() {
        return pulse(None, Some(ms));
    }
    let invalid =
        || format!("expected a duration in ms, true, false or a JSON object, got {text:?}");
    let json: serde_json::Value = serde_json::from_str(text).map_err(|_| invalid())?;
    // An object with only known fields: a typo must not pulse the relay.
    let Some(fields) = json.as_object() else {
        return Err(invalid());
    };
    if let Some(unknown) = fields
        .keys()
        .find(|k| !matches!(k.as_str(), "state" | "duration_ms"))
    {
        return Err(format!(
            "unknown field {unknown:?}; use state and duration_ms"
        ));
    }
    let state = match json.get("state") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            v.as_bool()
                .ok_or_else(|| "state must be true or false".to_string())?,
        ),
    };
    let ms = match json.get("duration_ms") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .ok_or_else(|| "duration_ms must be a number".to_string())?,
        ),
    };
    pulse(state, ms)
}

/// The relay's commands and the Sensor Module's, each with a filter of its
/// own.
fn command_filters(prefix: &str) -> [String; 2] {
    [
        format!("{prefix}/relay/+/+"),
        format!("{prefix}/io/+/+/set"),
    ]
}

/// What carries the app's messages (a seam for tests).
trait Link: Send {
    fn publish(&mut self, topic: String, payload: String) -> Result<(), MqttError>;
}

/// Hand a message on a command topic to `commands`. Brokers replay retained
/// messages to every new subscription (after a reconnect, too), so only live
/// messages count: a stored command must never fire.
fn on_message(
    prefix: &str,
    topic: &str,
    payload: &[u8],
    retain: bool,
    commands: &Sender<MqttCommand>,
) {
    if retain {
        if parse_command(prefix, topic, &[]).is_some() {
            warn_rarely(&format!("ignored retained MQTT command on {topic}"));
        }
        return;
    }
    match parse_command(prefix, topic, payload) {
        Some(Ok(cmd)) => {
            let _ = commands.send(cmd);
        }
        Some(Err(e)) => warn_rarely(&format!("ignored MQTT message on {topic}: {e}")),
        None => {}
    }
}

/// A warning about a message from the broker, at most one a minute: anyone
/// who can publish there could otherwise fill the log.
pub fn warn_rarely(message: &str) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let Ok(mut last) = LAST.lock() else {
        return;
    };
    if last.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
        *last = Some(Instant::now());
        warn!("{message} (more such messages are not logged for a minute)");
    }
}

/// The user's broker (Mosquitto, Home Assistant, ...) the app publishes to
/// as a client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientConfig {
    pub host: String,
    pub port: u16,
    /// TLS, checked against the system's root certificates.
    pub tls: bool,
    pub credentials: Option<(String, String)>,
    pub client_id: String,
    /// Subscribe to the command topics of the relay and the Sensor Module:
    /// only while control over MQTT is allowed, so others on the broker
    /// cannot fill the log.
    pub commands: bool,
}

/// News from the connection to the broker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    Connected,
    /// The connection failed or dropped; it is tried again by itself.
    Disconnected(String),
}

/// Longest wait between two connection attempts.
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// How long a connection must last before a drop is retried at once again.
/// A broker that accepts and then drops the client (the same client ID in
/// use elsewhere, an ACL refusing a publish, a retained message too big for
/// the client, replayed on every subscribe) would otherwise be reconnected
/// every second, each time logging, republishing and flipping the status.
const STABLE_LINK: Duration = Duration::from_secs(60);

/// How long a dropped link may take to send what is queued (the clears,
/// `offline`) and its disconnect.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// The system's root certificates for TLS. rumqttc's own default panics when
/// one certificate cannot be read; here it is skipped and logged.
fn tls_config() -> rumqttc::TlsConfiguration {
    let found = rustls_native_certs::load_native_certs();
    for e in &found.errors {
        warn!("a system certificate could not be loaded: {e}");
    }
    let mut roots = rustls::RootCertStore::empty();
    let (_, ignored) = roots.add_parsable_certificates(found.certs);
    if ignored > 0 {
        warn!("{ignored} system certificates were not usable");
    }
    rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth()
        .into()
}

/// The client connection to the broker.
struct ClientLink {
    client: rumqttc::Client,
    /// Since when the link is being dropped.
    stopping: Arc<Mutex<Option<Instant>>>,
}

impl Link for ClientLink {
    // Never blocks: while the broker is away, a full queue drops the value
    // (the next reading, or the republish on reconnect, brings it back).
    fn publish(&mut self, topic: String, payload: String) -> Result<(), MqttError> {
        self.client
            .try_publish(topic, rumqttc::QoS::AtMostOnce, true, payload.into_bytes())
            .map_err(|e| MqttError::Link(e.to_string()))
    }
}

impl Drop for ClientLink {
    fn drop(&mut self) {
        if let Ok(mut s) = self.stopping.lock() {
            *s = Some(Instant::now());
        }
        // Queued behind the last messages, which go out first; the thread
        // ends when the disconnect is sent (or after `STOP_GRACE`).
        let _ = self.client.try_disconnect();
    }
}

/// Connect to the broker on a background thread, which reconnects by itself,
/// and return a publisher. Commands go to `commands`, connection news
/// to `events`. The broker shows `<prefix>/status` as `offline` when the app
/// goes away without saying goodbye (the last will).
pub fn connect(
    cfg: &ClientConfig,
    prefix: &str,
    commands: Sender<MqttCommand>,
    events: Sender<LinkEvent>,
) -> Result<Publisher, MqttError> {
    let prefix = sanitize_prefix(prefix);
    let mut options = rumqttc::MqttOptions::new(cfg.client_id.clone(), cfg.host.clone(), cfg.port);
    options.set_keep_alive(Duration::from_secs(30));
    options.set_clean_session(true);
    options.set_last_will(rumqttc::LastWill::new(
        status_topic(&prefix),
        "offline",
        rumqttc::QoS::AtLeastOnce,
        true,
    ));
    if let Some((user, password)) = &cfg.credentials {
        options.set_credentials(user.clone(), password.clone());
    }
    if cfg.tls {
        options.set_transport(rumqttc::Transport::tls_with_config(tls_config()));
    }
    let (client, mut connection) = rumqttc::Client::new(options, 256);
    let stopping: Arc<Mutex<Option<Instant>>> = Arc::default();

    let thread_client = client.clone();
    let thread_prefix = prefix.clone();
    let subscribe = cfg.commands;
    let thread_stopping = stopping.clone();
    let address = format!("{}:{}", cfg.host, cfg.port);
    std::thread::Builder::new()
        .name("mqtt-client".into())
        .spawn(move || {
            let mut backoff = Duration::from_secs(1);
            let mut connected_at: Option<Instant> = None;
            let stopping = || thread_stopping.lock().ok().and_then(|s| *s);
            for notification in connection.iter() {
                if stopping().is_some_and(|t| t.elapsed() > STOP_GRACE) {
                    break;
                }
                match notification {
                    // Everything queued before it went out.
                    Ok(rumqttc::Event::Outgoing(rumqttc::Outgoing::Disconnect)) => break,
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => {
                        connected_at = Some(Instant::now());
                        // A clean session forgets subscriptions: subscribe on
                        // every connect.
                        if subscribe {
                            for filter in command_filters(&thread_prefix) {
                                let _ =
                                    thread_client.try_subscribe(filter, rumqttc::QoS::AtMostOnce);
                            }
                        }
                        info!("connected to the MQTT broker at {address}");
                        let _ = events.send(LinkEvent::Connected);
                    }
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                        on_message(&thread_prefix, &p.topic, &p.payload, p.retain, &commands);
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if stopping().is_some() {
                            break;
                        }
                        if connected_at
                            .take()
                            .is_some_and(|t| t.elapsed() >= STABLE_LINK)
                        {
                            backoff = Duration::from_secs(1);
                        }
                        warn!("MQTT broker at {address}: {e}");
                        let _ = events.send(LinkEvent::Disconnected(e.to_string()));
                        // Wait before the next attempt, ready to stop meanwhile.
                        let until = Instant::now() + backoff;
                        while Instant::now() < until && stopping().is_none() {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        backoff = (backoff * 2).min(MAX_BACKOFF);
                    }
                }
            }
        })?;
    Ok(Publisher::new(
        Box::new(ClientLink { client, stopping }),
        prefix,
    ))
}

fn status_topic(prefix: &str) -> String {
    format!("{prefix}/status")
}

/// Publishes readings to the broker.
pub struct Publisher {
    link: Box<dyn Link>,
    prefix: String,
    /// Channel of the relay topic published last, to clear it when the
    /// relay goes away or moves.
    relay_channel: Option<u8>,
    /// Topics holding a retained value, to clear them when they go stale.
    published: HashSet<String>,
    /// The Sensor Module's topics and payloads as last published, so only
    /// changes go out and the topics of a module that left can be cleared.
    io: BTreeMap<String, String>,
}

impl Publisher {
    fn new(link: Box<dyn Link>, prefix: String) -> Self {
        Self {
            link,
            prefix,
            relay_channel: None,
            published: HashSet::new(),
            io: BTreeMap::new(),
        }
    }

    fn publish(&mut self, topic: String, payload: String) -> Result<(), MqttError> {
        if payload.is_empty() {
            self.published.remove(&topic);
        } else {
            self.published.insert(topic.clone());
        }
        self.link.publish(topic, payload)
    }

    /// `<prefix>/status`: `online` while the app publishes, `offline` when
    /// it stops (and the last will, if the app vanishes).
    pub fn publish_status(&mut self, online: bool) -> Result<(), MqttError> {
        let payload = if online { "online" } else { "offline" };
        self.publish(status_topic(&self.prefix), payload.into())
    }

    /// Clear every retained value this publisher left on the broker.
    pub fn clear_all(&mut self) -> Result<(), MqttError> {
        // Nothing is left on the broker for `publish_io` to skip.
        self.io.clear();
        let all: Vec<String> = self.published.iter().cloned().collect();
        for topic in all {
            self.publish(topic, String::new())?;
        }
        Ok(())
    }

    /// Clear the retained values of metrics no longer measured on their
    /// channel, or by the sensor a topic names (a sensor or a whole module
    /// gone). `sources` are the sources measured now.
    pub fn retain_sources(&mut self, sources: &[SensorSource]) -> Result<(), MqttError> {
        let stem = format!("{}/", self.prefix);
        let stale: Vec<String> = self
            .published
            .iter()
            .filter(|topic| {
                let Some(rest) = topic.strip_prefix(&stem) else {
                    return false;
                };
                let mut parts = rest.split('/');
                let (Some(name), Some(channel), sensor, None) =
                    (parts.next(), parts.next(), parts.next(), parts.next())
                else {
                    return false;
                };
                let Ok(channel) = channel.parse::<u8>() else {
                    return false;
                };
                let metric = if name == "altitude" {
                    Some(Metric::Pressure)
                } else {
                    Metric::ALL.into_iter().find(|m| m.as_str() == name)
                };
                metric.is_some_and(|m| {
                    !sources.iter().any(|s| {
                        s.metric == m
                            && s.channel == channel
                            && match sensor {
                                Some(id) => s.id == id,
                                None => s.primary,
                            }
                    })
                })
            })
            .cloned()
            .collect();
        for topic in stale {
            self.publish(topic, String::new())?;
        }
        Ok(())
    }

    /// Relay state as a retained message: `true`, `false` or `null` when
    /// unknown; `None` (no relay) clears the topic.
    pub fn publish_relay(&mut self, relay: Option<&RelayInfo>) -> Result<(), MqttError> {
        let channel = relay.map(|r| r.channel);
        if let Some(old) = self.relay_channel
            && channel != Some(old)
        {
            self.publish(format!("{}/relay/{old}", self.prefix), String::new())?;
        }
        self.relay_channel = channel;
        match relay {
            Some(r) => {
                let payload = r.state.map_or("null".to_string(), |s| s.to_string());
                self.publish(format!("{}/relay/{}", self.prefix, r.channel), payload)
            }
            None => Ok(()),
        }
    }

    /// The Sensor Module's outputs and input C as retained values under
    /// `<prefix>/io/<channel>/` (see [`io_topics`]). Only what changed since
    /// the last call goes out, unless `force` (after a reconnect, when the
    /// broker may have lost them). Topics that are no longer wanted are
    /// cleared: all of them when the module is gone (`None`) or has moved to
    /// another channel, `c` when input C is off or has no settled value.
    pub fn publish_io(
        &mut self,
        io: Option<&SensorModuleInfo>,
        force: bool,
    ) -> Result<(), MqttError> {
        let wanted = io.map_or_else(Vec::new, |io| io_topics(&self.prefix, io));
        let stale: Vec<String> = self
            .io
            .keys()
            .filter(|topic| !wanted.iter().any(|(w, _)| w == *topic))
            .cloned()
            .collect();
        for topic in stale {
            self.publish(topic.clone(), String::new())?;
            self.io.remove(&topic);
        }
        for (topic, payload) in wanted {
            // Remembered only once sent: a refused message is tried again.
            if force || self.io.get(&topic) != Some(&payload) {
                self.publish(topic.clone(), payload.clone())?;
                self.io.insert(topic, payload);
            }
        }
        Ok(())
    }

    /// The GPS position as retained plain numbers under
    /// `<prefix>/gps/<channel>/`: latitude, longitude, altitude (m) and
    /// satellites. Without a fix the position keeps its last value; `None`
    /// (no module) clears them all.
    pub fn publish_gps(&mut self, gps: Option<&GpsInfo>) -> Result<(), MqttError> {
        let stem = format!("{}/gps/", self.prefix);
        let Some(g) = gps else {
            let stale: Vec<String> = self
                .published
                .iter()
                .filter(|t| t.starts_with(&stem))
                .cloned()
                .collect();
            for topic in stale {
                self.publish(topic, String::new())?;
            }
            return Ok(());
        };
        // The module moved to another channel: its old topics go.
        let mine = format!("{stem}{}/", g.channel);
        let moved: Vec<String> = self
            .published
            .iter()
            .filter(|t| t.starts_with(&stem) && !t.starts_with(&mine))
            .cloned()
            .collect();
        for topic in moved {
            self.publish(topic, String::new())?;
        }
        let values = [
            ("latitude", g.latitude.map(|v| format!("{v:.7}"))),
            ("longitude", g.longitude.map(|v| format!("{v:.7}"))),
            ("altitude", g.altitude.map(|v| format!("{v:.1}"))),
            ("satellites", Some(g.satellites.to_string())),
        ];
        for (name, payload) in values {
            if let Some(p) = payload {
                self.publish(format!("{stem}{}/{name}", g.channel), p)?;
            }
        }
        Ok(())
    }

    /// Publish a reading; `sources` name the sensors of a channel's
    /// reading for their own topics.
    pub fn publish_reading(
        &mut self,
        reading: &Reading,
        sources: &[SensorSource],
    ) -> Result<(), MqttError> {
        for (topic, payload) in topics(&self.prefix, reading, sources) {
            self.publish(topic, payload)?;
        }
        Ok(())
    }
}

/// Make a topic prefix safe: no wildcards or spaces, no empty levels, no
/// leading/trailing slash. Multi-level prefixes (`home/office/tower`) are fine.
pub fn sanitize_prefix(prefix: &str) -> String {
    let levels: Vec<String> = prefix
        .split('/')
        .map(|level| {
            level
                .trim()
                .chars()
                .map(|c| match c {
                    '+' | '#' | ' ' => '-',
                    c => c,
                })
                .collect::<String>()
        })
        .filter(|level| !level.is_empty())
        .collect();
    if levels.is_empty() {
        DEFAULT_PREFIX.into()
    } else {
        levels.join("/")
    }
}

/// Topic/payload pairs for the Sensor Module, under
/// `{prefix}/io/{channel}/`: `vdd` (`true` or `false`, not on R1.0, which
/// cannot switch it), `a` and `b` (`off`, `4k7` or `56r`) and `c` (`true`
/// for logic 1), which exists only while input C is read and has a value.
pub fn io_topics(prefix: &str, io: &SensorModuleInfo) -> Vec<(String, String)> {
    let stem = format!("{prefix}/io/{}", io.channel);
    let mut out = Vec::new();
    if let Some(vdd) = io.vdd {
        out.push((format!("{stem}/vdd"), vdd.to_string()));
    }
    out.push((format!("{stem}/a"), io.a.as_str().to_string()));
    out.push((format!("{stem}/b"), io.b.as_str().to_string()));
    if io.c_status == InputStatus::Ok
        && let Some(c) = io.c
    {
        out.push((format!("{stem}/c"), c.to_string()));
    }
    out
}

/// Topic/payload pairs for a reading of one channel or of a further sensor
/// on it (missing values are skipped, since an empty retained payload would
/// clear the topic). A channel's reading goes to `{prefix}/{metric}/{channel}`
/// and, for each value whose primary source is among `sources`, to
/// `{prefix}/{metric}/{channel}/{sensor}` too; a further sensor's reading
/// only to the latter.
pub fn topics(prefix: &str, r: &Reading, sources: &[SensorSource]) -> Vec<(String, String)> {
    let channel = r.channel;
    let mut out = Vec::new();
    for (name, metric, payload) in values(r) {
        let Some(payload) = payload else {
            continue;
        };
        match &r.sensor {
            Some(sensor) => out.push((format!("{prefix}/{name}/{channel}/{sensor}"), payload)),
            None => {
                out.push((format!("{prefix}/{name}/{channel}"), payload.clone()));
                if let Some(s) = sources
                    .iter()
                    .find(|s| s.metric == metric && s.channel == channel && s.primary)
                {
                    out.push((format!("{prefix}/{name}/{channel}/{}", s.id), payload));
                }
            }
        }
    }
    out
}

/// The topic name, metric (pressure for the altitude) and payload of each
/// value of a reading.
fn values(r: &Reading) -> [(&'static str, Metric, Option<String>); 7] {
    let v = &r.values;
    [
        (
            "temperature",
            Metric::Temperature,
            v.temperature.map(|t| format!("{t:.2}")),
        ),
        (
            "humidity",
            Metric::Humidity,
            v.humidity.map(|h| format!("{h:.1}")),
        ),
        (
            "illuminance",
            Metric::Illuminance,
            v.illuminance.map(|l| format!("{l:.1}")),
        ),
        (
            "pressure",
            Metric::Pressure,
            v.pressure.map(|p| format!("{p:.2}")),
        ),
        (
            "altitude",
            Metric::Pressure,
            r.altitude.map(|a| format!("{a:.1}")),
        ),
        ("co2", Metric::Co2, v.co2.map(|c| format!("{c:.0}"))),
        ("voc", Metric::Voc, v.voc.map(|c| format!("{c:.0}"))),
    ]
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;
    use crate::model::Values;
    use crate::sensor_module::{InputStatus, Revision};

    #[test]
    fn topic_layout() {
        let r = Reading {
            ts: 0,
            device: "x".into(),
            channel: 1,
            sensor: None,
            values: Values {
                temperature: Some(23.456),
                humidity: Some(45.21),
                illuminance: None,
                pressure: Some(98_765.25),
                co2: None,
                voc: None,
            },
            altitude: Some(312.44),
        };
        assert_eq!(
            topics("tower", &r, &[]),
            vec![
                ("tower/temperature/1".to_string(), "23.46".to_string()),
                ("tower/humidity/1".to_string(), "45.2".to_string()),
                ("tower/pressure/1".to_string(), "98765.25".to_string()),
                ("tower/altitude/1".to_string(), "312.4".to_string()),
            ]
        );
    }

    fn source(metric: Metric, channel: u8, id: &str, primary: bool) -> SensorSource {
        SensorSource {
            metric,
            channel,
            module: crate::model::ModuleKind::HumidityTag,
            sensor: "X".into(),
            address: 0,
            id: id.into(),
            primary,
        }
    }

    /// GitHub issue #2: a Humidity Tag next to a Climate Module R2.
    #[test]
    fn every_sensor_has_its_own_topic() {
        let sources = [
            source(Metric::Temperature, 0, "sht30-45", true),
            source(Metric::Humidity, 0, "sht30-45", true),
            source(Metric::Temperature, 0, "sht20-40", false),
            source(Metric::Humidity, 0, "sht20-40", false),
        ];
        let channel = Reading {
            ts: 0,
            device: "x".into(),
            channel: 0,
            sensor: None,
            values: Values {
                temperature: Some(23.5),
                humidity: Some(41.0),
                ..Values::default()
            },
            altitude: None,
        };
        let tag = Reading {
            sensor: Some("sht20-40".into()),
            values: Values {
                temperature: Some(5.5),
                humidity: Some(80.0),
                ..Values::default()
            },
            ..channel.clone()
        };
        let pairs = |r: &Reading| -> Vec<String> {
            topics("tower", r, &sources)
                .into_iter()
                .map(|(t, p)| format!("{t}={p}"))
                .collect()
        };
        assert_eq!(
            pairs(&channel),
            vec![
                "tower/temperature/0=23.50",
                "tower/temperature/0/sht30-45=23.50",
                "tower/humidity/0=41.0",
                "tower/humidity/0/sht30-45=41.0",
            ],
            "the channel's topics stay as they were"
        );
        assert_eq!(
            pairs(&tag),
            vec![
                "tower/temperature/0/sht20-40=5.50",
                "tower/humidity/0/sht20-40=80.0"
            ]
        );
    }

    #[test]
    fn prefix_sanitizing() {
        assert_eq!(sanitize_prefix("tower"), "tower");
        assert_eq!(
            sanitize_prefix(" /home//office/ tower #1/ "),
            "home/office/tower--1"
        );
        assert_eq!(sanitize_prefix("  "), "tower");
        assert_eq!(sanitize_prefix("a/+/b"), "a/-/b");
    }

    /// A link that records what it is asked to do.
    #[derive(Clone, Default)]
    struct FakeLink(Arc<Mutex<Vec<String>>>);

    impl FakeLink {
        fn take(&self) -> Vec<String> {
            self.0
                .lock()
                .map(|mut v| std::mem::take(&mut *v))
                .unwrap_or_default()
        }
    }

    impl Link for FakeLink {
        fn publish(&mut self, topic: String, payload: String) -> Result<(), MqttError> {
            if let Ok(mut v) = self.0.lock() {
                v.push(format!("{topic}={payload}"));
            }
            Ok(())
        }
    }

    fn fake(prefix: &str) -> (Publisher, FakeLink) {
        let link = FakeLink::default();
        let publisher = Publisher::new(Box::new(link.clone()), prefix.into());
        (publisher, link)
    }

    fn reading(channel: u8) -> Reading {
        Reading {
            ts: 0,
            device: "x".into(),
            channel,
            sensor: None,
            values: Values {
                pressure: Some(100_000.0),
                ..Default::default()
            },
            altitude: Some(110.0),
        }
    }

    #[test]
    fn the_publisher_keeps_track_of_its_topics() -> Result<(), MqttError> {
        let (mut p, link) = fake("t");
        p.publish_status(true)?;
        let barometer = [source(Metric::Pressure, 1, "mpl3115a2-60", true)];
        p.publish_reading(&reading(1), &barometer)?;
        assert_eq!(
            link.take(),
            vec![
                "t/status=online",
                "t/pressure/1=100000.00",
                "t/pressure/1/mpl3115a2-60=100000.00",
                "t/altitude/1=110.0",
                "t/altitude/1/mpl3115a2-60=110.0"
            ]
        );
        // Channel 1 lost its barometer (pressure and altitude go), not its
        // thermometer.
        let thermometer = [source(Metric::Temperature, 1, "tmp112-48", true)];
        p.retain_sources(&thermometer)?;
        let mut cleared = link.take();
        cleared.sort();
        assert_eq!(
            cleared,
            vec![
                "t/altitude/1/mpl3115a2-60=",
                "t/altitude/1=",
                "t/pressure/1/mpl3115a2-60=",
                "t/pressure/1="
            ]
        );
        p.retain_sources(&thermometer)?;
        assert!(link.take().is_empty(), "cleared once");
        // A further sensor gone: only its own topics go.
        let mut tag = reading(1);
        tag.sensor = Some("sht20-40".into());
        tag.values = Values {
            temperature: Some(5.0),
            ..Values::default()
        };
        tag.altitude = None;
        p.publish_reading(&tag, &thermometer)?;
        link.take();
        p.retain_sources(&thermometer)?;
        assert_eq!(link.take(), vec!["t/temperature/1/sht20-40="]);
        p.publish_reading(&reading(0), &[])?;
        link.take();
        p.clear_all()?;
        let mut cleared = link.take();
        cleared.sort();
        assert_eq!(cleared, vec!["t/altitude/0=", "t/pressure/0=", "t/status="]);
        Ok(())
    }

    #[test]
    fn a_relay_moving_to_another_channel_clears_the_old_topic() -> Result<(), MqttError> {
        let (mut p, link) = fake("t");
        let relay = |channel, state| RelayInfo {
            channel,
            address: 0x3B,
            state,
            pulse_until: None,
        };
        p.publish_relay(Some(&relay(0, None)))?;
        p.publish_relay(Some(&relay(1, Some(true))))?;
        p.publish_relay(None)?;
        assert_eq!(
            link.take(),
            vec![
                "t/relay/0=null",
                "t/relay/0=",
                "t/relay/1=true",
                "t/relay/1="
            ]
        );
        Ok(())
    }

    fn mqtt_packet(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        let mut len = body.len();
        loop {
            let mut b = (len % 128) as u8;
            len /= 128;
            if len > 0 {
                b |= 0x80;
            }
            out.push(b);
            if len == 0 {
                break;
            }
        }
        out.extend_from_slice(body);
        out
    }

    fn mqtt_str(s: &str) -> Vec<u8> {
        let mut v = (s.len() as u16).to_be_bytes().to_vec();
        v.extend_from_slice(s.as_bytes());
        v
    }

    fn read_packet(stream: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
        let mut h = [0u8; 1];
        stream.read_exact(&mut h)?;
        let (mut len, mut mult) = (0usize, 1usize);
        loop {
            let mut b = [0u8; 1];
            stream.read_exact(&mut b)?;
            len += usize::from(b[0] & 0x7F) * mult;
            mult *= 128;
            if b[0] & 0x80 == 0 {
                break;
            }
        }
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body)?;
        Ok((h[0], body))
    }

    /// What the test broker saw.
    #[derive(Default)]
    struct Seen {
        /// The CONNECT packet's body.
        connect: Vec<u8>,
        /// Topic, payload and retain flag of every PUBLISH.
        published: Vec<(String, String, bool)>,
        /// The client said goodbye (DISCONNECT).
        disconnected: bool,
        /// Every topic filter of every SUBSCRIBE.
        subscriptions: Vec<String>,
    }

    /// A one-client MQTT 3.1.1 broker for the tests: it answers CONNECT,
    /// SUBSCRIBE and PINGREQ, records PUBLISHes, and sends `send` messages
    /// (topic, payload, retain) to the client once it has subscribed.
    struct TestBroker {
        port: u16,
        seen: Arc<Mutex<Seen>>,
        send: crossbeam_channel::Sender<(String, String, bool)>,
    }

    fn test_broker() -> std::io::Result<TestBroker> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (send, outbox) = crossbeam_channel::unbounded::<(String, String, bool)>();
        let record = seen.clone();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let Ok(writer) = stream.try_clone() else {
                return;
            };
            let writer = Arc::new(Mutex::new(writer));
            let write = |w: &Arc<Mutex<TcpStream>>, packet: Vec<u8>| {
                if let Ok(mut w) = w.lock() {
                    let _ = w.write_all(&packet);
                }
            };
            let mut subscribed = false;
            while let Ok((kind, body)) = read_packet(&mut stream) {
                match kind & 0xF0 {
                    0x10 => {
                        if let Ok(mut s) = record.lock() {
                            s.connect = body;
                        }
                        write(&writer, vec![0x20, 2, 0, 0]);
                    }
                    0x30 => {
                        let tlen = usize::from(u16::from_be_bytes([body[0], body[1]]));
                        let topic = String::from_utf8_lossy(&body[2..2 + tlen]).into_owned();
                        let qos = (kind >> 1) & 3;
                        let start = 2 + tlen + if qos > 0 { 2 } else { 0 };
                        let payload = String::from_utf8_lossy(&body[start..]).into_owned();
                        if let Ok(mut s) = record.lock() {
                            s.published.push((topic, payload, kind & 1 == 1));
                        }
                        if qos == 1 {
                            write(&writer, vec![0x40, 2, body[2 + tlen], body[3 + tlen]]);
                        }
                    }
                    0x80 => {
                        // After the packet id: (filter, requested QoS) pairs.
                        let mut at = 2;
                        while at + 2 <= body.len() {
                            let len = usize::from(u16::from_be_bytes([body[at], body[at + 1]]));
                            let filter = String::from_utf8_lossy(&body[at + 2..at + 2 + len]);
                            if let Ok(mut s) = record.lock() {
                                s.subscriptions.push(filter.into_owned());
                            }
                            at += 2 + len + 1;
                        }
                        write(&writer, vec![0x90, 3, body[0], body[1], 0]);
                        if !subscribed {
                            subscribed = true;
                            let w = writer.clone();
                            let outbox = outbox.clone();
                            std::thread::spawn(move || {
                                for (topic, payload, retain) in outbox {
                                    let mut packet = mqtt_str(&topic);
                                    packet.extend_from_slice(payload.as_bytes());
                                    write(&w, mqtt_packet(0x30 | u8::from(retain), &packet));
                                }
                            });
                        }
                    }
                    0xA0 => write(&writer, vec![0xB0, 2, body[0], body[1]]),
                    0xC0 => write(&writer, vec![0xD0, 0]),
                    0xE0 => {
                        if let Ok(mut s) = record.lock() {
                            s.disconnected = true;
                        }
                        break;
                    }
                    _ => {}
                }
            }
        });
        Ok(TestBroker { port, seen, send })
    }

    fn client(
        port: u16,
        prefix: &str,
    ) -> Result<
        (
            Publisher,
            crossbeam_channel::Receiver<MqttCommand>,
            crossbeam_channel::Receiver<LinkEvent>,
        ),
        MqttError,
    > {
        let (commands, received) = crossbeam_channel::unbounded();
        let (events_tx, events) = crossbeam_channel::unbounded();
        let publisher = connect(
            &ClientConfig {
                host: "127.0.0.1".into(),
                port,
                tls: false,
                credentials: Some(("ha".into(), "secret".into())),
                client_id: "tower-bridge-test".into(),
                commands: true,
            },
            prefix,
            commands,
            events_tx,
        )?;
        Ok((publisher, received, events))
    }

    #[test]
    fn the_client_publishes_retained_values_with_a_last_will()
    -> Result<(), Box<dyn std::error::Error>> {
        let broker = test_broker()?;
        let (mut publisher, _received, events) = client(broker.port, "ext")?;
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5))?,
            LinkEvent::Connected
        );
        publisher.publish_status(true)?;
        publisher.publish_reading(&reading(0), &[])?;
        std::thread::sleep(Duration::from_millis(300));
        let seen = broker.seen.lock().map_err(|_| "lock")?;
        assert_eq!(
            seen.published,
            vec![
                ("ext/status".into(), "online".into(), true),
                ("ext/pressure/0".into(), "100000.00".into(), true),
                ("ext/altitude/0".into(), "110.0".into(), true),
            ]
        );
        // CONNECT: protocol, level 4, flags, keepalive, client id, will, login.
        let c = &seen.connect;
        assert_eq!(&c[..7], b"\x00\x04MQTT\x04");
        let flags = c[7];
        assert_eq!(flags & 0xC0, 0xC0, "username and password");
        assert_eq!(flags & 0x24, 0x24, "a retained last will");
        let text = String::from_utf8_lossy(c);
        assert!(text.contains("tower-bridge-test"));
        assert!(text.contains("ext/status") && text.contains("offline"));
        Ok(())
    }

    #[test]
    fn commands_from_the_broker_arrive_but_retained_ones_do_not()
    -> Result<(), Box<dyn std::error::Error>> {
        let broker = test_broker()?;
        let (_publisher, received, events) = client(broker.port, "ext")?;
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5))?,
            LinkEvent::Connected
        );
        // The relay and the Sensor Module's outputs each have a filter, in
        // two requests (the test broker answers a SUBSCRIBE with one return
        // code).
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && broker.seen.lock().map_err(|_| "lock")?.subscriptions.len() < 2
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            broker.seen.lock().map_err(|_| "lock")?.subscriptions,
            vec!["ext/relay/+/+", "ext/io/+/+/set"]
        );
        // As a broker replays stored messages to a new subscription.
        broker
            .send
            .send(("ext/relay/0/set".into(), "true".into(), true))?;
        broker
            .send
            .send(("ext/io/0/a/set".into(), "4k7".into(), true))?;
        broker
            .send
            .send(("ext/io/0/vdd/set".into(), "true".into(), true))?;
        broker
            .send
            .send(("ext/relay/0/set".into(), "false".into(), false))?;
        broker
            .send
            .send(("ext/io/0/a/set".into(), "56R".into(), false))?;
        // An input cannot be set.
        broker
            .send
            .send(("ext/io/0/c/set".into(), "true".into(), false))?;
        broker
            .send
            .send(("ext/io/1/vdd/set".into(), "false".into(), false))?;
        assert_eq!(
            received.recv_timeout(Duration::from_secs(3))?,
            MqttCommand::SetRelay {
                channel: 0,
                state: false
            }
        );
        assert_eq!(
            received.recv_timeout(Duration::from_secs(3))?,
            MqttCommand::SetIo {
                channel: 0,
                change: IoChange {
                    a: Some(Pull::PullUp56r),
                    ..IoChange::default()
                }
            }
        );
        assert_eq!(
            received.recv_timeout(Duration::from_secs(3))?,
            MqttCommand::SetIo {
                channel: 1,
                change: IoChange {
                    vdd: Some(false),
                    ..IoChange::default()
                }
            }
        );
        assert!(received.recv_timeout(Duration::from_millis(300)).is_err());
        Ok(())
    }

    #[test]
    fn an_unreachable_broker_is_reported_and_retried() -> Result<(), Box<dyn std::error::Error>> {
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let (client, _received, events) = client(port, "ext")?;
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(5))?,
            LinkEvent::Disconnected(_)
        ));
        // Retried after a pause, not in a tight loop.
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(5))?,
            LinkEvent::Disconnected(_)
        ));
        assert!(events.try_recv().is_err());
        drop(client);
        Ok(())
    }

    #[test]
    fn parses_relay_commands() {
        let cmd = |topic: &str, payload: &str| parse_command("tower", topic, payload.as_bytes());
        assert_eq!(cmd("tower/temperature/0", "1"), None);
        assert_eq!(cmd("other/relay/0/set", "true"), None);
        assert_eq!(cmd("tower/relay/0", "true"), None, "the state topic");
        assert_eq!(
            cmd("tower/relay/0/set", " False\n"),
            Some(Ok(MqttCommand::SetRelay {
                channel: 0,
                state: false
            }))
        );
        assert_eq!(
            cmd("tower/relay/1/set", "\"true\""),
            Some(Ok(MqttCommand::SetRelay {
                channel: 1,
                state: true
            }))
        );
        assert!(matches!(cmd("tower/relay/0/set", "on"), Some(Err(_))));
        assert!(matches!(cmd("tower/relay/x/set", "true"), Some(Err(_))));
        assert_eq!(
            cmd("tower/relay/0/pulse", ""),
            Some(Ok(MqttCommand::PulseRelay {
                channel: 0,
                state: None,
                duration: None
            }))
        );
        assert_eq!(
            cmd("tower/relay/0/pulse", "1500"),
            Some(Ok(MqttCommand::PulseRelay {
                channel: 0,
                state: None,
                duration: Some(Duration::from_millis(1500))
            }))
        );
        assert_eq!(
            cmd(
                "tower/relay/0/pulse",
                r#"{"state": true, "duration_ms": 3000}"#
            ),
            Some(Ok(MqttCommand::PulseRelay {
                channel: 0,
                state: Some(true),
                duration: Some(Duration::from_secs(3))
            }))
        );
        assert!(matches!(cmd("tower/relay/0/pulse", "-5"), Some(Err(_))));
        for junk in [
            "null",
            "[]",
            "\"foo\"",
            r#"{"duration": 3000}"#,
            r#"{"durationMs": 3000}"#,
        ] {
            assert!(
                matches!(cmd("tower/relay/0/pulse", junk), Some(Err(_))),
                "{junk} must not pulse"
            );
        }
        assert!(matches!(
            cmd("tower/relay/0/pulse", r#"{"state": "on"}"#),
            Some(Err(_))
        ));
    }

    #[test]
    fn parses_io_commands() {
        let cmd = |topic: &str, payload: &str| parse_command("tower", topic, payload.as_bytes());
        let set = |channel, change| Some(Ok(MqttCommand::SetIo { channel, change }));
        let vdd = |on| IoChange {
            vdd: Some(on),
            ..IoChange::default()
        };
        let a = |pull| IoChange {
            a: Some(pull),
            ..IoChange::default()
        };
        let b = |pull| IoChange {
            b: Some(pull),
            ..IoChange::default()
        };
        assert_eq!(cmd("tower/io/0/vdd", "true"), None, "the state topic");
        assert_eq!(cmd("tower/io/0/a/get", "off"), None, "not a command");
        assert_eq!(cmd("tower/io/0", "true"), None);
        assert_eq!(cmd("other/io/0/vdd/set", "true"), None);
        assert_eq!(cmd("tower/temperature/0/set", "1"), None);
        assert_eq!(cmd("tower/io/0/vdd/set", " False\n"), set(0, vdd(false)));
        assert_eq!(cmd("tower/io/1/vdd/set", "\"true\""), set(1, vdd(true)));
        // Pulls are not case sensitive.
        assert_eq!(cmd("tower/io/0/a/set", "4k7"), set(0, a(Pull::PullUp4k7)));
        assert_eq!(cmd("tower/io/0/a/set", "56R"), set(0, a(Pull::PullUp56r)));
        assert_eq!(cmd("tower/io/1/a/set", " OFF "), set(1, a(Pull::Off)));
        assert_eq!(
            cmd("tower/io/0/b/set", "\"4K7\""),
            set(0, b(Pull::PullUp4k7))
        );
        assert_eq!(cmd("tower/io/0/b/set", "Off"), set(0, b(Pull::Off)));
        // What is not a state of its terminal changes nothing.
        for (topic, junk) in [
            ("tower/io/0/vdd/set", "on"),
            ("tower/io/0/vdd/set", "4k7"),
            ("tower/io/0/vdd/set", ""),
            ("tower/io/0/a/set", "true"),
            ("tower/io/0/a/set", "5k"),
            ("tower/io/0/b/set", ""),
            ("tower/io/x/a/set", "off"),
            ("tower/io/0/c/set", "true"),
            ("tower/io/0/d/set", "true"),
        ] {
            assert!(
                matches!(cmd(topic, junk), Some(Err(_))),
                "{topic} {junk:?} must not change anything"
            );
        }
        let on = MqttCommand::SetIo {
            channel: 1,
            change: vdd(true),
        };
        assert_eq!(on.channel(), 1);
    }

    /// A Sensor Module R1.1 for the topic tests.
    fn module(channel: u8) -> SensorModuleInfo {
        SensorModuleInfo {
            channel,
            address: 0x3E,
            revision: Revision::R1_1,
            vdd: Some(false),
            a: Pull::Off,
            b: Pull::PullUp56r,
            c: None,
            c_status: InputStatus::Disabled,
        }
    }

    #[test]
    fn io_topics_follow_the_module() -> Result<(), MqttError> {
        let (mut p, link) = fake("t");
        let m = module(0);
        p.publish_io(Some(&m), false)?;
        assert_eq!(
            link.take(),
            vec!["t/io/0/vdd=false", "t/io/0/a=off", "t/io/0/b=56r"],
            "input C is not read: no topic"
        );
        p.publish_io(Some(&m), false)?;
        assert!(link.take().is_empty(), "only what changed goes out");
        // A broker that lost its retained values, or a new connection.
        p.publish_io(Some(&m), true)?;
        assert_eq!(
            link.take(),
            vec!["t/io/0/vdd=false", "t/io/0/a=off", "t/io/0/b=56r"],
            "forced: everything"
        );

        let m = SensorModuleInfo {
            a: Pull::PullUp4k7,
            ..m
        };
        p.publish_io(Some(&m), false)?;
        assert_eq!(link.take(), vec!["t/io/0/a=4k7"]);

        // Input C: a value only while it is read and settled.
        let m = SensorModuleInfo {
            vdd: Some(true),
            c: Some(true),
            c_status: InputStatus::Ok,
            ..m
        };
        p.publish_io(Some(&m), false)?;
        assert_eq!(link.take(), vec!["t/io/0/vdd=true", "t/io/0/c=true"]);
        let m = SensorModuleInfo {
            c: Some(false),
            ..m
        };
        p.publish_io(Some(&m), false)?;
        assert_eq!(link.take(), vec!["t/io/0/c=false"]);
        let unsettled = SensorModuleInfo {
            c: None,
            ..m.clone()
        };
        p.publish_io(Some(&unsettled), false)?;
        assert_eq!(link.take(), vec!["t/io/0/c="], "unknown: cleared");
        p.publish_io(Some(&m), false)?;
        assert_eq!(link.take(), vec!["t/io/0/c=false"]);
        let off = SensorModuleInfo {
            c_status: InputStatus::Disabled,
            ..m.clone()
        };
        p.publish_io(Some(&off), false)?;
        assert_eq!(link.take(), vec!["t/io/0/c="], "turned off: cleared");
        // Whatever the status, a value without a working input is no news.
        let stray = SensorModuleInfo {
            c: Some(true),
            c_status: InputStatus::Unsupported,
            ..m.clone()
        };
        p.publish_io(Some(&stray), false)?;
        assert!(link.take().is_empty());

        // R1.0 has no VDD switch.
        let r1_0 = SensorModuleInfo {
            revision: Revision::R1_0,
            vdd: None,
            c: None,
            c_status: InputStatus::NotAvailable,
            ..m.clone()
        };
        p.publish_io(Some(&r1_0), false)?;
        assert_eq!(link.take(), vec!["t/io/0/vdd="]);

        // Another channel: the old topics go first.
        let moved = SensorModuleInfo {
            channel: 1,
            ..r1_0.clone()
        };
        p.publish_io(Some(&moved), false)?;
        assert_eq!(
            link.take(),
            vec!["t/io/0/a=", "t/io/0/b=", "t/io/1/a=4k7", "t/io/1/b=56r"]
        );

        // No module: nothing stays, once.
        p.publish_io(None, false)?;
        assert_eq!(link.take(), vec!["t/io/1/a=", "t/io/1/b="]);
        p.publish_io(None, false)?;
        assert!(link.take().is_empty());

        // After the module is back, and after a clear of everything, the
        // values go out again.
        p.publish_io(Some(&module(0)), false)?;
        assert_eq!(link.take().len(), 3);
        p.clear_all()?;
        let mut cleared = link.take();
        cleared.sort();
        assert_eq!(cleared, vec!["t/io/0/a=", "t/io/0/b=", "t/io/0/vdd="]);
        p.publish_io(Some(&module(0)), false)?;
        assert_eq!(link.take().len(), 3);
        Ok(())
    }

    /// A link that refuses its first `n` messages.
    struct FlakyLink {
        refuse: usize,
        sent: Arc<Mutex<Vec<String>>>,
    }

    impl Link for FlakyLink {
        fn publish(&mut self, topic: String, payload: String) -> Result<(), MqttError> {
            if self.refuse > 0 {
                self.refuse -= 1;
                return Err(MqttError::Link("queue full".into()));
            }
            if let Ok(mut v) = self.sent.lock() {
                v.push(format!("{topic}={payload}"));
            }
            Ok(())
        }
    }

    #[test]
    fn an_io_value_the_link_refused_is_published_again() -> Result<(), MqttError> {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let mut p = Publisher::new(
            Box::new(FlakyLink {
                refuse: 2,
                sent: sent.clone(),
            }),
            "t".into(),
        );
        let m = module(0);
        assert!(p.publish_io(Some(&m), false).is_err());
        assert!(sent.lock().map(|s| s.is_empty()).unwrap_or(false));
        // Without a cache entry for what failed, the next change brings it.
        assert!(p.publish_io(Some(&m), false).is_err());
        p.publish_io(Some(&m), false)?;
        assert_eq!(
            sent.lock().map(|s| s.clone()).unwrap_or_default(),
            vec!["t/io/0/vdd=false", "t/io/0/a=off", "t/io/0/b=56r"]
        );
        Ok(())
    }

    #[test]
    fn stopping_sends_every_clear_and_then_disconnects() -> Result<(), Box<dyn std::error::Error>> {
        let broker = test_broker()?;
        let (mut publisher, _received, events) = client(broker.port, "old")?;
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5))?,
            LinkEvent::Connected
        );
        publisher.publish_status(true)?;
        for channel in 0..2 {
            publisher.publish_reading(&reading(channel), &[])?;
        }
        std::thread::sleep(Duration::from_millis(200));
        // A prefix change: clear everything, say offline, go.
        publisher.clear_all()?;
        publisher.publish_status(false)?;
        drop(publisher);
        std::thread::sleep(Duration::from_millis(500));
        let seen = broker.seen.lock().map_err(|_| "lock")?;
        for topic in [
            "old/pressure/0",
            "old/altitude/0",
            "old/pressure/1",
            "old/altitude/1",
        ] {
            assert!(
                seen.published
                    .iter()
                    .any(|(t, p, _)| t == topic && p.is_empty()),
                "{topic} cleared: {:?}",
                seen.published
            );
        }
        assert_eq!(seen.published.last().map(|p| p.1.as_str()), Some("offline"));
        assert!(seen.disconnected, "a clean disconnect");
        Ok(())
    }
}
