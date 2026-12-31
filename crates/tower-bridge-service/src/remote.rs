//! Another TOWER Bridge instance, reached through its API server: the CLI
//! next to the running app or `tower-bridge-cli run`, and the desktop app
//! following a remote bridge.

use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower_bridge_core::acquisition::{AcqError, RescanOutcome};
use tower_bridge_core::alerts::{ActiveAlert, AlertRule, AlertRules};
use tower_bridge_core::api::{Body, read_body, send, tls};
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{DeviceState, Metric, Reading, known_entries};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::store::{AlertLogEntry, History};

use crate::settings::ApiSettings;
use crate::state::MqttState;

const TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// An API server's address (`host` or `host:port`), its token and, for
/// HTTPS, the trusted certificate's fingerprint.
#[derive(Clone, Debug)]
pub struct Client {
    address: String,
    token: String,
    pinned: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    // A read timeout ends in `WouldBlock` on Unix.
    #[error("{}", if .0.kind() == io::ErrorKind::WouldBlock { "timed out".to_string() } else { .0.to_string() })]
    Io(#[from] io::Error),
    /// The server answered with an error (`code` from its JSON body, empty
    /// when it had none).
    #[error("{message}")]
    Status {
        status: u16,
        code: String,
        message: String,
    },
    #[error("unexpected answer: {0}")]
    Invalid(#[from] serde_json::Error),
    #[error(transparent)]
    Certificate(tls::Untrusted),
    #[error(transparent)]
    NotTls(tls::NotTls),
    /// Versions 1.2.x ignore the choice of values and the missing token.
    #[error(
        "TOWER Bridge {0} is running there and writes the dashboard link only with every value and the token; nothing was written, update it to 1.3.0 or later"
    )]
    OldDashboardLink(String),
}

/// What `/api/v1/status` says.
#[derive(Debug, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub version: String,
    pub device: DeviceState,
    pub relay: Option<RelayInfo>,
    #[serde(default)]
    pub nfc: Option<NfcInfo>,
    #[serde(default)]
    pub mqtt: Option<MqttState>,
    pub sample_interval_ms: u64,
    #[serde(deserialize_with = "known_entries")]
    pub active_alerts: Vec<ActiveAlert>,
}

#[derive(Deserialize)]
struct Alerts {
    rules: AlertRules,
}

#[derive(Deserialize)]
struct Latest {
    readings: Vec<Reading>,
}

#[derive(Deserialize)]
struct Range {
    first: i64,
    last: i64,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    code: String,
    message: String,
}

impl Client {
    pub fn new(
        address: impl Into<String>,
        token: impl Into<String>,
        pinned: Option<String>,
    ) -> Self {
        Self {
            address: address.into(),
            token: token.into(),
            pinned,
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Connect to the server; without a port, to the API server's default.
    pub fn connect(&self, read_timeout: Duration) -> io::Result<TcpStream> {
        let mut last = io::Error::new(io::ErrorKind::NotFound, "no address found");
        for addr in self.addrs()? {
            match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                Ok(s) => {
                    s.set_read_timeout(Some(read_timeout))?;
                    s.set_write_timeout(Some(TIMEOUT))?;
                    return Ok(s);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// The server's addresses; without a port, at the API server's default.
    pub fn addrs(&self) -> io::Result<Vec<SocketAddr>> {
        Ok(match self.address.to_socket_addrs() {
            Ok(a) => a.collect(),
            Err(_) => (self.address.as_str(), ApiSettings::default().port)
                .to_socket_addrs()?
                .collect(),
        })
    }

    /// Send a request on `stream`; the body of a successful answer.
    fn open(
        &self,
        stream: TcpStream,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Body, RemoteError> {
        let auth = format!("Bearer {}", self.token);
        let host = stream.peer_addr()?.to_string();
        let mut headers = vec![("Host", host.as_str()), ("Accept", "application/json")];
        if !self.token.is_empty() {
            headers.push(("Authorization", auth.as_str()));
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        if !body.is_empty() {
            headers.push(("Content-Type", "application/json"));
        }
        let r = match &self.pinned {
            None => send(stream, method, path, &headers, body.as_bytes())?,
            Some(pinned) => {
                let stream = tls::connect(stream, pinned).map_err(|e| {
                    let inner = e.get_ref();
                    match inner.and_then(|i| i.downcast_ref::<tls::Untrusted>()) {
                        Some(u) => RemoteError::Certificate(u.clone()),
                        None if inner.is_some_and(|i| i.is::<tls::NotTls>()) => {
                            RemoteError::NotTls(tls::NotTls)
                        }
                        None => e.into(),
                    }
                })?;
                send(stream, method, path, &headers, body.as_bytes())?
            }
        };
        if (200..300).contains(&r.status) {
            return Ok(r.body);
        }
        let raw = read_body(r.body)?;
        let detail = serde_json::from_slice::<ErrorBody>(&raw)
            .map(|e| e.error)
            .unwrap_or(ErrorDetail {
                code: String::new(),
                message: String::from_utf8_lossy(&raw).trim().to_string(),
            });
        Err(RemoteError::Status {
            status: r.status,
            code: detail.code,
            message: detail.message.chars().take(300).collect(),
        })
    }

    fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, RemoteError> {
        let body = self.open(self.connect(TIMEOUT)?, method, path, body)?;
        Ok(serde_json::from_slice(&read_body(body)?)?)
    }

    /// `None` when the server says the thing is not there (404 `no_...`).
    fn get_optional<T: DeserializeOwned>(&self, path: &str) -> Result<Option<T>, RemoteError> {
        match self.call("GET", path, None) {
            Err(RemoteError::Status {
                status: 404, code, ..
            }) if code.starts_with("no_") || code == "not_found" => Ok(None),
            r => r.map(Some),
        }
    }

    pub fn status(&self) -> Result<Status, RemoteError> {
        self.call("GET", "/api/v1/status", None)
    }

    pub fn latest(&self) -> Result<Vec<Reading>, RemoteError> {
        Ok(self
            .get_optional::<Latest>("/api/v1/readings/latest")?
            .map(|l| l.readings)
            .unwrap_or_default())
    }

    pub fn gps(&self) -> Result<Option<GpsInfo>, RemoteError> {
        self.get_optional("/api/v1/gps")
    }

    pub fn history(&self, from: i64, to: i64, max_points: usize) -> Result<History, RemoteError> {
        self.call(
            "GET",
            &format!("/api/v1/readings?from={from}&to={to}&max_points={max_points}"),
            None,
        )
    }

    pub fn data_range(&self) -> Result<Option<(i64, i64)>, RemoteError> {
        let body = self.open(
            self.connect(TIMEOUT)?,
            "GET",
            "/api/v1/readings/range",
            None,
        )?;
        let raw = read_body(body)?;
        if raw.is_empty() {
            return Ok(None);
        }
        let r: Range = serde_json::from_slice(&raw)?;
        Ok(Some((r.first, r.last)))
    }

    pub fn alert_log(&self, limit: usize) -> Result<Vec<AlertLogEntry>, RemoteError> {
        self.call("GET", &format!("/api/v1/alerts/log?limit={limit}"), None)
    }

    pub fn identify(&self) -> Result<(), RemoteError> {
        self.call::<Value>("POST", "/api/v1/device/identify", Some(json!({})))
            .map(|_| ())
    }

    pub fn rescan(&self) -> Result<RescanOutcome, RemoteError> {
        self.call("POST", "/api/v1/device/rescan", Some(json!({})))
    }

    pub fn set_relay(&self, state: bool) -> Result<RelayInfo, RemoteError> {
        self.call("PUT", "/api/v1/relay", Some(json!({ "state": state })))
    }

    pub fn pulse_relay(
        &self,
        state: Option<bool>,
        duration_ms: Option<u64>,
    ) -> Result<RelayInfo, RemoteError> {
        self.call(
            "POST",
            "/api/v1/relay/pulse",
            Some(json!({ "state": state, "duration_ms": duration_ms })),
        )
    }

    pub fn write_nfc(&self, url: &str) -> Result<NfcInfo, RemoteError> {
        self.call("PUT", "/api/v1/nfc", Some(json!({ "url": url })))
    }

    /// Write a link to the phone dashboard of the bridge that answers here.
    /// An instance that would ignore `metrics` or `token` writes nothing: the
    /// tag would give away a token the user chose to leave out.
    pub fn write_dashboard_link(
        &self,
        host: Option<&str>,
        metrics: &[Metric],
        token: bool,
    ) -> Result<NfcInfo, RemoteError> {
        if !metrics.is_empty() || !token {
            let version = self.status()?.version;
            if version.starts_with("1.2.") {
                return Err(RemoteError::OldDashboardLink(version));
            }
        }
        self.call(
            "POST",
            "/api/v1/nfc/dashboard",
            Some(json!({ "host": host, "metrics": metrics, "token": token })),
        )
    }

    pub fn alert_rules(&self) -> Result<AlertRules, RemoteError> {
        Ok(self.call::<Alerts>("GET", "/api/v1/alerts", None)?.rules)
    }

    /// Replace one alert rule; returns the rule as saved.
    pub fn set_alert_rule(
        &self,
        metric: Metric,
        rule: &AlertRule,
    ) -> Result<AlertRule, RemoteError> {
        self.call(
            "PUT",
            &format!("/api/v1/alerts/{}", metric.as_str()),
            Some(serde_json::to_value(rule)?),
        )
    }

    /// The readings of `[from, to)` as CSV, read as they arrive.
    pub fn readings_csv(&self, from: i64, to: i64) -> Result<Body, RemoteError> {
        self.open(
            self.connect(TIMEOUT)?,
            "GET",
            &format!("/api/v1/readings.csv?from={from}&to={to}"),
            None,
        )
    }

    /// Open the live events (Server-Sent Events) on `stream`.
    pub fn events(&self, stream: TcpStream) -> Result<Body, RemoteError> {
        self.open(stream, "GET", "/api/v1/events", None)
    }
}

impl From<RemoteError> for AcqError {
    fn from(e: RemoteError) -> Self {
        match e {
            RemoteError::Status { code, .. } if code == "no_relay" => AcqError::NoRelay,
            RemoteError::Status { code, .. } if code == "no_nfc" => AcqError::NoNfc,
            RemoteError::Io(_)
            | RemoteError::Certificate(_)
            | RemoteError::NotTls(_)
            | RemoteError::Status { status: 503, .. } => AcqError::NotConnected,
            RemoteError::Status { status: 403, .. } => AcqError::ControlDisabled,
            RemoteError::Status { message, .. } => AcqError::Bus(message),
            RemoteError::Invalid(e) => AcqError::Bus(e.to_string()),
            e @ RemoteError::OldDashboardLink(_) => AcqError::Bus(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// An instance of `version` that answers every request; returns its
    /// address and the methods and paths it was asked for.
    fn instance(version: &str) -> io::Result<(String, crossbeam_channel::Receiver<String>)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?.to_string();
        let (tx, rx) = crossbeam_channel::unbounded();
        let status = json!({ "version": version, "device": { "status": "searching" },
            "relay": null, "sample_interval_ms": 10_000, "active_alerts": [] });
        let nfc = json!({ "channel": 0, "address": 8, "part": "NT3H2111", "url": null,
            "formatted": true });
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { return };
                // To the end of the body: closing a socket with unread data
                // resets the connection on Windows, and the answer is lost.
                let mut reader = BufReader::new(&s);
                let mut asked = String::new();
                let _ = reader.read_line(&mut asked);
                let asked = asked.split(" HTTP").next().unwrap_or_default().to_string();
                let mut body = 0;
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    if let Some(n) = line.strip_prefix("Content-Length: ") {
                        body = n.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let _ = reader.read_exact(&mut vec![0; body]);
                let body = if asked.starts_with("GET") {
                    &status
                } else {
                    &nfc
                }
                .to_string();
                let _ = tx.send(asked);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Ok((address, rx))
    }

    #[test]
    fn metrics_and_modules_of_a_newer_instance_do_not_fail_the_answer() -> TestResult {
        let alert = |metric: &str| {
            json!({ "metric": metric, "channel": 0, "bound": "high", "value": 1.0,
                "threshold": 0.5, "since": 0 })
        };
        let status: Status = serde_json::from_value(json!({
            "version": "9.0.0",
            "device": { "status": "searching" },
            "relay": null,
            "sample_interval_ms": 10_000,
            "active_alerts": [alert("temperature"), alert("radiation")],
        }))?;
        assert_eq!(status.active_alerts.len(), 1);
        let source = |module: &str| {
            json!({ "metric": "temperature", "channel": 0, "module": module, "sensor": "TMP112",
                "address": 0x48 })
        };
        let found: RescanOutcome = serde_json::from_value(json!({
            "status": "found",
            "sources": [source("temperature_tag"), source("module_of_2030")],
        }))?;
        let RescanOutcome::Found { sources } = found else {
            panic!("{found:?}");
        };
        assert_eq!(sources.len(), 1);
        Ok(())
    }

    #[test]
    fn a_dashboard_link_an_old_instance_cannot_write_is_not_written() -> TestResult {
        let (address, asked) = instance("1.2.2")?;
        let old = Client::new(address, "", None);
        for (metrics, token) in [(&[][..], false), (&[Metric::Temperature][..], true)] {
            let r = old.write_dashboard_link(None, metrics, token);
            assert!(matches!(&r, Err(RemoteError::OldDashboardLink(v)) if v == "1.2.2"));
        }
        // Every value with the token is what it writes anyway.
        old.write_dashboard_link(None, &[], true)?;
        let asked: Vec<_> = asked.try_iter().collect();
        assert_eq!(
            asked,
            [
                "GET /api/v1/status",
                "GET /api/v1/status",
                "POST /api/v1/nfc/dashboard"
            ]
        );
        let (address, _asked) = instance("1.3.0")?;
        Client::new(address, "", None).write_dashboard_link(None, &[Metric::Co2], false)?;
        Ok(())
    }
}
