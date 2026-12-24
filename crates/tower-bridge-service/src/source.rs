//! A remote bridge: another instance (`tower-bridge-cli run` on a Raspberry
//! Pi) followed through its API. Its live events stand in for the
//! acquisition thread's, and commands go to it over REST.

use std::io::BufReader;
use std::net::{Shutdown, TcpStream, UdpSocket};
use std::sync::{Arc, Weak};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use parking_lot::Mutex;
use serde::Deserialize;
use tower_bridge_core::acquisition::{AcqCommand, AcqEvent, Acquisition, Reply};
use tower_bridge_core::alerts::{ActiveAlert, AlertRules};
use tower_bridge_core::api::read_line;
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{DeviceErrorKind, DeviceState, Reading, known_entries};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tracing::warn;

use crate::hub::HubMsg;
use crate::remote::{Client, RemoteError};
use crate::state::ServiceState;

/// Twice the server's keep-alive, so a dead connection fails a read.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Seconds between attempts to connect, starting over after a stream opened.
const RETRY: [u64; 4] = [1, 2, 5, 10];

/// The remote bridge's alert limits and interval, shown instead of the local ones.
#[derive(Clone, Debug)]
pub struct RemoteSettings {
    pub alerts: AlertRules,
    pub sample_interval_ms: u64,
}

#[derive(Deserialize)]
struct Snapshot {
    device: DeviceState,
    readings: Vec<Reading>,
    #[serde(deserialize_with = "known_entries")]
    active_alerts: Vec<ActiveAlert>,
    relay: Option<RelayInfo>,
    nfc: Option<NfcInfo>,
    gps: Option<GpsInfo>,
}

/// Follow `client`, sending its events to `events`.
pub(crate) fn spawn_remote(
    client: Client,
    state: Weak<ServiceState>,
    events: Sender<AcqEvent>,
) -> std::io::Result<Acquisition> {
    let (tx, rx) = crossbeam_channel::unbounded();
    let (stop_tx, stop_rx) = crossbeam_channel::bounded::<()>(0);
    let socket = Arc::new(Mutex::new(None));
    let follower = Follower {
        client: client.clone(),
        events,
        state,
        socket: socket.clone(),
        stop: stop_rx,
    };
    let reader = std::thread::Builder::new()
        .name("remote-events".into())
        .spawn(move || follower.run())?;
    let join = std::thread::Builder::new()
        .name("remote".into())
        .spawn(move || {
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    AcqCommand::Identify(reply) => answer(reply, client.identify()),
                    AcqCommand::Rescan(reply) => answer(reply, client.rescan()),
                    AcqCommand::SetRelay(on, reply) => answer(reply, client.set_relay(on)),
                    AcqCommand::PulseRelay {
                        state,
                        duration,
                        reply,
                    } => answer(
                        reply,
                        client.pulse_relay(state, u64::try_from(duration.as_millis()).ok()),
                    ),
                    AcqCommand::WriteNfcUrl(url, reply) => answer(reply, client.write_nfc(&url)),
                    AcqCommand::SetInterval(_) | AcqCommand::SetChannel(_) => {}
                    AcqCommand::Shutdown => break,
                }
            }
            // A blocking read of the stream ends only when its socket does.
            drop(stop_tx);
            if let Some(s) = socket.lock().take() {
                let _ = s.shutdown(Shutdown::Both);
            }
            let _ = reader.join();
        })?;
    Ok(Acquisition::adopt(tx, join))
}

fn answer<T>(reply: Option<Reply<T>>, result: Result<T, RemoteError>) {
    if let Some(reply) = reply {
        let _ = reply.send(result.map_err(Into::into));
    }
}

struct Follower {
    client: Client,
    events: Sender<AcqEvent>,
    state: Weak<ServiceState>,
    socket: Arc<Mutex<Option<TcpStream>>>,
    /// Disconnected when the source stops.
    stop: Receiver<()>,
}

impl Follower {
    fn stopped(&self) -> bool {
        matches!(self.stop.try_recv(), Err(TryRecvError::Disconnected))
    }

    fn send(&self, e: AcqEvent) {
        let _ = self.events.send(e);
    }

    fn hub(&self, msg: HubMsg) {
        if let Some(state) = self.state.upgrade() {
            let _ = state.hub_tx.send(msg);
        }
    }

    fn run(&self) {
        self.send(AcqEvent::Device(DeviceState::Searching));
        let mut attempt = 0;
        let mut failing = false;
        loop {
            let mut opened = false;
            let result = self.follow(&mut opened);
            if self.stopped() {
                return;
            }
            if opened {
                attempt = 0;
                failing = false;
                self.send(AcqEvent::Relay(None));
                self.send(AcqEvent::Nfc(None));
                self.send(AcqEvent::Gps(None));
            }
            match result {
                Ok(()) => self.send(AcqEvent::Device(DeviceState::Searching)),
                Err(e) => {
                    if !failing {
                        warn!("remote bridge {}: {e}", self.client.address());
                        failing = true;
                    }
                    self.send(AcqEvent::Device(self.device_error(&e)));
                    // Each attempt sends the token unencrypted.
                    if matches!(&e, RemoteError::Status { code, .. } if code == "https_required") {
                        let _ = self.stop.recv();
                        return;
                    }
                }
            }
            let wait = Duration::from_secs(RETRY[attempt.min(RETRY.len() - 1)]);
            attempt += 1;
            if let Err(RecvTimeoutError::Disconnected) = self.stop.recv_timeout(wait) {
                return;
            }
        }
    }

    fn device_error(&self, e: &RemoteError) -> DeviceState {
        let (kind, message) = match e {
            RemoteError::Certificate(_) => (DeviceErrorKind::UntrustedCertificate, e.to_string()),
            RemoteError::NotTls(_) => (DeviceErrorKind::HttpsMismatch, e.to_string()),
            RemoteError::Status { code, .. } if code == "https_required" => {
                (DeviceErrorKind::HttpsMismatch, e.to_string())
            }
            RemoteError::Status { status: 401, .. } => {
                (DeviceErrorKind::Unauthorized, e.to_string())
            }
            RemoteError::Io(_) if self.own_address() => (
                DeviceErrorKind::OwnAddress,
                format!("{}: {e}", self.client.address()),
            ),
            RemoteError::Io(_) => (
                DeviceErrorKind::Unreachable,
                format!("{}: {e}", self.client.address()),
            ),
            _ => (DeviceErrorKind::RemoteFailed, e.to_string()),
        };
        DeviceState::Error { kind, message }
    }

    fn own_address(&self) -> bool {
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let port = state.settings().api.port;
        self.client.addrs().is_ok_and(|addrs| {
            addrs
                .iter()
                .any(|a| a.port() == port && UdpSocket::bind((a.ip(), 0)).is_ok())
        })
    }

    /// Follow the stream until it ends; sets `opened` once it delivered an event.
    fn follow(&self, opened: &mut bool) -> Result<(), RemoteError> {
        let status = self.client.status()?;
        let alerts = self.client.alert_rules()?;
        let stream = self.client.connect(READ_TIMEOUT)?;
        {
            let mut socket = self.socket.lock();
            if self.stopped() {
                return Ok(());
            }
            *socket = Some(stream.try_clone()?);
        }
        let body = self.client.events(stream)?;
        if let Some(state) = self.state.upgrade() {
            *state.remote_settings.write() = Some(RemoteSettings {
                alerts,
                sample_interval_ms: status.sample_interval_ms,
            });
            let settings = state.settings();
            state
                .observer()
                .settings_changed(&state, &settings, &settings);
        }
        let mut body = BufReader::new(body);
        let mut line = String::new();
        let mut event = String::new();
        loop {
            line.clear();
            if read_line(&mut body, &mut line)? == 0 {
                return Ok(());
            }
            if let Some(name) = line.strip_prefix("event:") {
                event = name.trim().to_string();
            } else if let Some(data) = line.strip_prefix("data:") {
                self.dispatch(&event, data.trim())?;
                *opened = true;
            }
        }
    }

    fn dispatch(&self, event: &str, data: &str) -> Result<(), RemoteError> {
        match event {
            "snapshot" => {
                let s: Snapshot = serde_json::from_str(data)?;
                self.send(AcqEvent::Device(s.device));
                for r in s.readings {
                    self.send(AcqEvent::Reading(r));
                }
                self.send(AcqEvent::Relay(s.relay));
                self.send(AcqEvent::Nfc(s.nfc));
                self.send(AcqEvent::Gps(s.gps));
                self.hub(HubMsg::RemoteAlerts(s.active_alerts));
            }
            "reading" => self.send(AcqEvent::Reading(serde_json::from_str(data)?)),
            "device" => self.send(AcqEvent::Device(serde_json::from_str(data)?)),
            "relay" => self.send(AcqEvent::Relay(serde_json::from_str(data)?)),
            "nfc" => self.send(AcqEvent::Nfc(serde_json::from_str(data)?)),
            "gps" => self.send(AcqEvent::Gps(serde_json::from_str(data)?)),
            "alerts" => {
                let mut json = serde_json::Deserializer::from_str(data);
                self.hub(HubMsg::RemoteAlerts(known_entries(&mut json)?));
            }
            // One of a metric this build does not know is skipped, as in `known_entries`.
            "alert" => {
                if let Ok(alert) = serde_json::from_str(data) {
                    self.hub(HubMsg::RemoteAlert(alert));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tower_bridge_core::model::Metric;
    use tower_bridge_core::store;

    use super::*;
    use crate::observer::Silent;
    use crate::paths::Paths;
    use crate::service::{Mode, Service, ServiceConfig};
    use crate::settings::{RemoteBridge, Settings};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn start(dir: &std::path::Path, remote_bridge: bool) -> Result<Service, crate::StartError> {
        Service::start(ServiceConfig {
            paths: Paths {
                data_dir: dir.to_path_buf(),
                portable: false,
                custom: true,
            },
            mode: Mode::Full,
            simulated: true,
            program: "test".into(),
            version: "0".into(),
            observer: Arc::new(Silent),
            remote_bridge,
        })
    }

    fn wait(what: &str, done: impl Fn() -> bool) -> TestResult {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !done() {
            if Instant::now() > deadline {
                return Err(format!("waited in vain for {what}").into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn has_data(service: &Service) -> Result<bool, Box<dyn std::error::Error>> {
        let conn = store::open_reader(&service.paths.db_file())?;
        Ok(store::data_range(&conn)?.is_some())
    }

    #[test]
    fn alerts_of_unknown_metrics_do_not_end_the_stream() -> TestResult {
        let (_stop_tx, stop) = crossbeam_channel::bounded(0);
        let (events, received) = crossbeam_channel::unbounded();
        let follower = Follower {
            client: Client::new("127.0.0.1:1", "", None),
            events,
            state: Weak::new(),
            socket: Arc::default(),
            stop,
        };
        let alert = |metric: &str| {
            serde_json::json!({ "metric": metric, "channel": 0, "bound": "high", "kind": "triggered",
                "since": 0, "ts": 0, "threshold": 1.0, "value": 2.0, "notify": true })
        };
        let alerts = serde_json::json!([alert("radon"), alert("co2")]);
        let snapshot = serde_json::json!({ "device": { "status": "searching" }, "readings": [],
            "active_alerts": alerts, "relay": null, "nfc": null, "gps": null });
        let known: Snapshot = serde_json::from_value(snapshot.clone())?;
        assert_eq!(known.active_alerts.len(), 1);
        follower.dispatch("snapshot", &snapshot.to_string())?;
        assert!(matches!(received.try_recv()?, AcqEvent::Device(_)));
        follower.dispatch("alerts", &alerts.to_string())?;
        follower.dispatch("alert", &alert("radon").to_string())?;
        Ok(())
    }

    #[test]
    fn follows_another_instance_through_its_api() -> TestResult {
        let port = std::net::TcpListener::bind("127.0.0.1:0")?
            .local_addr()?
            .port();
        let dir_a = tempfile::tempdir()?;
        let a = start(dir_a.path(), false)?;
        a.update_settings(|s| {
            s.api.enabled = true;
            s.api.allow_control = true;
            s.api.port = port;
            s.sample_interval_ms = 2_000;
            s.alerts.get_mut(Metric::Temperature).max = Some(30.0);
        })?;

        let dir_b = tempfile::tempdir()?;
        let mut settings = Settings {
            sample_interval_ms: 4_000,
            ..Settings::default()
        };
        settings.bridge.remotes.push(RemoteBridge {
            name: "A".into(),
            address: format!("127.0.0.1:{port}"),
            token: "not-the-token-at-all".into(),
            ..Default::default()
        });
        settings.bridge.selected = "A".into();
        settings.save(&dir_b.path().join("settings.json"))?;
        let b = start(dir_b.path(), true)?;
        wait("a refused token", || {
            matches!(
                *b.device.read(),
                DeviceState::Error {
                    kind: DeviceErrorKind::Unauthorized,
                    ..
                }
            )
        })?;

        let token = a.settings().api.token.clone();
        b.update_settings(|s| s.bridge.remotes[0].token = token)?;
        wait("the remote bridge", || {
            matches!(*b.device.read(), DeviceState::Ready { .. })
                && !b.latest.read().is_empty()
                && b.relay.read().is_some()
                && b.remote_settings.read().is_some()
        })?;
        let shown = b.shown_settings();
        assert_eq!(shown.alerts.get(Metric::Temperature).max, Some(30.0));
        assert_eq!(shown.sample_interval_ms, 2_000);

        let mut edited = (*shown).clone();
        edited.alerts.get_mut(Metric::Temperature).max = Some(35.0);
        let shown = b.apply_shown_settings(edited)?;
        assert_eq!(shown.alerts.get(Metric::Temperature).max, Some(35.0));
        assert_eq!(a.settings().alerts.get(Metric::Temperature).max, Some(35.0));
        assert_eq!(
            b.settings().alerts,
            Settings::default().alerts,
            "the local limits stay"
        );

        b.set_relay(true)?;
        assert_eq!(a.relay.read().and_then(|r| r.state), Some(true));
        assert!(!has_data(&b)?, "nothing recorded from the remote bridge");

        b.update_settings(|s| s.bridge.selected.clear())?;
        wait("readings of its own", || has_data(&b).unwrap_or(false))?;
        let shown = b.shown_settings();
        assert_eq!(shown.alerts, Settings::default().alerts);
        assert_eq!(shown.sample_interval_ms, 4_000);

        b.shutdown(Duration::from_secs(2));
        a.shutdown(Duration::from_secs(2));
        Ok(())
    }
}
