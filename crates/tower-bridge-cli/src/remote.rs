//! The running desktop app or `tower-bridge-cli run`, reached through its
//! local API server: it holds the bridge, so commands go to it.
//!
//! The access token goes only to a server that the running instance has
//! marked as its own (see `tower_bridge_service::lock`). Where the settings
//! name a port that nothing confirms, the request goes without a token:
//! another program, or another user's, may listen there.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower_bridge_core::alerts::ActiveAlert;
use tower_bridge_core::api::request;
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{DeviceState, Reading};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::store::History;
use tower_bridge_service::api::{Endpoint, endpoint};
use tower_bridge_service::lock::Holder;
use tower_bridge_service::settings::{ApiSettings, Settings};
use tower_bridge_service::{MqttState, Paths};

use crate::exit;

const TIMEOUT: Duration = Duration::from_secs(15);

pub struct Remote {
    paths: Paths,
    api: ApiSettings,
    /// The shared settings, for display preferences.
    pub settings_file: std::path::PathBuf,
    /// Who runs, for messages.
    pub holder: Holder,
    /// The warning about an unconfirmed server has been given.
    warned: AtomicBool,
}

/// The instance runs but serves no API: nothing to reach it by.
pub fn api_off(holder: &Holder) -> anyhow::Error {
    crate::failure(
        exit::BUSY,
        format!("{holder} is running and holds the bridge"),
        Some(
            "turn on its API server (in the app: Settings, API & MCP, Enable API server; for `run`: `config set api.enabled true` while it is stopped), or stop it",
        ),
    )
}

/// What `/api/v1/status` says.
#[derive(Debug, Deserialize)]
pub struct Status {
    pub device: DeviceState,
    pub relay: Option<RelayInfo>,
    #[serde(default)]
    pub nfc: Option<NfcInfo>,
    #[serde(default)]
    pub mqtt: Option<MqttState>,
    pub sample_interval_ms: u64,
    pub active_alerts: Vec<ActiveAlert>,
}

#[derive(Deserialize)]
struct Latest {
    readings: Vec<Reading>,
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

impl Remote {
    pub fn new(paths: &Paths, settings: &Settings, holder: Holder) -> Self {
        Self {
            paths: paths.clone(),
            api: settings.api.clone(),
            settings_file: paths.settings_file(),
            holder,
            warned: AtomicBool::new(false),
        }
    }

    /// Where the server is now, if it runs at all. Worked out for every call:
    /// the instance may stop its server, or start it elsewhere.
    fn endpoint(&self) -> Option<Endpoint> {
        endpoint(&self.paths, &self.api)
    }

    fn url_of(port: u16) -> String {
        format!(
            "http://{}",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
        )
    }

    /// Where it is reached, for messages.
    pub fn url(&self) -> String {
        Self::url_of(self.endpoint().map_or(self.api.port, |e| e.port))
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Option<Vec<u8>>> {
        let Some(endpoint) = self.endpoint() else {
            return Err(api_off(&self.holder));
        };
        let url = Self::url_of(endpoint.port);
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), endpoint.port);
        // The token only for a server the instance has confirmed as its own.
        let token = if endpoint.confirmed {
            self.api.token.as_str()
        } else {
            ""
        };
        if !endpoint.confirmed
            && !self.api.token.is_empty()
            && !self.warned.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(
                "{} has not confirmed the API server at {url} as its own: sending no access token",
                self.holder
            );
        }
        let auth = format!("Bearer {token}");
        let mut headers = vec![("Accept", "application/json")];
        if !token.is_empty() {
            headers.push(("Authorization", auth.as_str()));
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        if !body.is_empty() {
            headers.push(("Content-Type", "application/json"));
        }
        let r = request(addr, method, path, &headers, body.as_bytes(), TIMEOUT).map_err(|e| {
            crate::failure(
                exit::BUSY,
                format!(
                    "{} holds the bridge, but its API server at {url} does not answer: {e}",
                    self.holder
                ),
                Some(if endpoint.confirmed {
                    "check the API server in its settings (enabled, port), or stop it"
                } else {
                    "its API server is not listening: see its log (the port may be taken by another program), or stop it"
                }),
            )
        })?;
        if (200..300).contains(&r.status) {
            return Ok(Some(r.body));
        }
        let detail = serde_json::from_slice::<ErrorBody>(&r.body)
            .map(|e| e.error)
            .unwrap_or(ErrorDetail {
                code: String::new(),
                message: String::from_utf8_lossy(&r.body).trim().to_string(),
            });
        match r.status {
            404 if detail.code.starts_with("no_") || detail.code == "not_found" => Ok(None),
            401 if !endpoint.confirmed => Err(crate::failure(
                exit::ERROR,
                format!(
                    "{} asks for the access token, which was not sent: it has not confirmed the API server at {url} as its own",
                    self.holder
                ),
                Some(
                    "update it to TOWER Bridge 1.2.0 or later; if it is, its API server is not running and another program answers on this port (see its log, or give one of them another api.port)",
                ),
            )),
            401 => Err(crate::failure(
                exit::ERROR,
                format!(
                    "{} refused the access token: {}",
                    self.holder, detail.message
                ),
                Some("the token in settings.json is not the one it runs with: restart it"),
            )),
            403 => Err(crate::failure(
                exit::ERROR,
                format!("{} does not allow changes over its API", self.holder),
                Some(
                    "turn on Allow changes (in the app: Settings, API & MCP), or `config set api.allow_control true` while it is stopped",
                ),
            )),
            _ => Err(anyhow::anyhow!(
                "{} answered {}: {}",
                self.holder,
                r.status,
                detail.message
            )),
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<Option<T>> {
        match self.call("GET", path, None)? {
            Some(body) => serde_json::from_slice(&body)
                .with_context(|| format!("reading {path} from {}", self.holder))
                .map(Some),
            None => Ok(None),
        }
    }

    fn send<T: DeserializeOwned>(&self, method: &str, path: &str, body: Value) -> Result<T> {
        let body = self.call(method, path, Some(body))?.ok_or_else(|| {
            crate::failure(exit::NOT_FOUND, format!("{path}: not connected"), None)
        })?;
        serde_json::from_slice(&body).with_context(|| format!("reading the answer of {path}"))
    }

    pub fn status(&self) -> Result<Status> {
        self.get("/api/v1/status")?
            .ok_or_else(|| anyhow::anyhow!("{} has no status", self.holder))
    }

    pub fn latest(&self) -> Result<Vec<Reading>> {
        Ok(self
            .get::<Latest>("/api/v1/readings/latest")?
            .map(|l| l.readings)
            .unwrap_or_default())
    }

    pub fn gps(&self) -> Result<Option<GpsInfo>> {
        self.get("/api/v1/gps")
    }

    pub fn history(&self, from: i64, to: i64, max_points: usize) -> Result<History> {
        self.get(&format!(
            "/api/v1/readings?from={from}&to={to}&max_points={max_points}"
        ))?
        .ok_or_else(|| anyhow::anyhow!("no history"))
    }

    pub fn identify(&self) -> Result<()> {
        self.send::<Value>("POST", "/api/v1/device/identify", json!({}))
            .map(|_| ())
    }

    pub fn rescan(&self) -> Result<()> {
        self.send::<Value>("POST", "/api/v1/device/rescan", json!({}))
            .map(|_| ())
    }

    pub fn set_relay(&self, state: bool) -> Result<RelayInfo> {
        self.send("PUT", "/api/v1/relay", json!({ "state": state }))
    }

    pub fn pulse_relay(&self, state: Option<bool>, duration_ms: Option<u64>) -> Result<RelayInfo> {
        self.send(
            "POST",
            "/api/v1/relay/pulse",
            json!({ "state": state, "duration_ms": duration_ms }),
        )
    }

    pub fn write_nfc(&self, url: &str) -> Result<NfcInfo> {
        self.send("PUT", "/api/v1/nfc", json!({ "url": url }))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use tower_bridge_service::Paths;
    use tower_bridge_service::lock::ServerMark;

    use super::*;
    use crate::Failure;

    const OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
    const UNAUTHORIZED: &str =
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    const TOKEN: &str = "secret-token-0123456789";

    /// Answers one request with `reply`; hands back what it received.
    fn answer_once(listener: TcpListener, reply: &'static str) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let Ok((mut conn, _)) = listener.accept() else {
                return String::new();
            };
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match conn.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            let _ = conn.write_all(reply.as_bytes());
            String::from_utf8_lossy(&request).to_ascii_lowercase()
        })
    }

    struct Setup {
        _dir: tempfile::TempDir,
        paths: Paths,
        settings: Settings,
    }

    /// Settings that point at `port`, with a token.
    fn setup(port: u16) -> std::io::Result<Setup> {
        let dir = tempfile::tempdir()?;
        let paths = Paths {
            data_dir: dir.path().to_path_buf(),
            portable: false,
            custom: true,
        };
        let mut settings = Settings::default();
        settings.api.enabled = true;
        settings.api.port = port;
        settings.api.token = TOKEN.into();
        Ok(Setup {
            _dir: dir,
            paths,
            settings,
        })
    }

    fn holder() -> Holder {
        Holder {
            program: Some("tower-bridge".into()),
            pid: None,
        }
    }

    fn failure_of(result: Result<Option<Vec<u8>>>) -> Failure {
        match result {
            Err(e) => e.downcast::<Failure>().unwrap_or_else(|e| Failure {
                code: 0,
                message: format!("not a failure: {e}"),
                hint: None,
            }),
            Ok(_) => Failure {
                code: 0,
                message: "succeeded".into(),
                hint: None,
            },
        }
    }

    #[test]
    fn the_token_goes_only_to_a_confirmed_port() -> Result<()> {
        let configured = TcpListener::bind("127.0.0.1:0")?;
        let marked = TcpListener::bind("127.0.0.1:0")?;
        let setup = setup(configured.local_addr()?.port())?;
        let mark = ServerMark::hold(
            &setup.paths.data_dir,
            marked.local_addr()?.port(),
            "tower-bridge",
        )?;
        let remote = Remote::new(&setup.paths, &setup.settings, holder());

        // The instance marks another port than the settings name: that one,
        // with the token.
        let request = answer_once(marked, OK);
        assert!(remote.call("GET", "/api/v1/status", None)?.is_some());
        let request = request.join().map_err(|_| anyhow::anyhow!("server"))?;
        assert!(
            request.contains(&format!("authorization: bearer {TOKEN}")),
            "{request}"
        );

        // The mark is gone (the instance stopped its server): the configured
        // port may be anyone's, and gets no token.
        drop(mark);
        let request = answer_once(configured, UNAUTHORIZED);
        let failed = failure_of(remote.call("GET", "/api/v1/status", None));
        let request = request.join().map_err(|_| anyhow::anyhow!("server"))?;
        assert!(!request.contains("authorization"), "{request}");
        assert!(!request.contains(TOKEN), "{request}");
        assert!(
            failed.message.contains("was not sent"),
            "{}",
            failed.message
        );
        assert_eq!(failed.code, exit::ERROR);
        assert!(failed.hint.is_some_and(|h| h.contains("1.2.0")));
        Ok(())
    }

    #[test]
    fn a_refusal_of_the_token_sent_to_the_instance_says_to_restart_it() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let setup = setup(port)?;
        let _mark = ServerMark::hold(&setup.paths.data_dir, port, "tower-bridge")?;
        let remote = Remote::new(&setup.paths, &setup.settings, holder());
        let request = answer_once(listener, UNAUTHORIZED);
        let failed = failure_of(remote.call("GET", "/api/v1/status", None));
        request.join().map_err(|_| anyhow::anyhow!("server"))?;
        assert!(
            failed.message.contains("refused the access token"),
            "{}",
            failed.message
        );
        assert!(
            failed
                .hint
                .is_some_and(|h| h.contains("not the one it runs with"))
        );
        Ok(())
    }

    #[test]
    fn a_port_nobody_listens_on_is_not_confirmed_either() -> Result<()> {
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let setup = setup(port)?;
        let remote = Remote::new(&setup.paths, &setup.settings, holder());
        let failed = failure_of(remote.call("GET", "/api/v1/status", None));
        assert_eq!(failed.code, exit::BUSY);
        assert!(
            failed.hint.is_some_and(|h| h.contains("is not listening")),
            "{}",
            failed.message
        );
        Ok(())
    }

    #[test]
    fn a_server_that_was_turned_off_says_so() -> Result<()> {
        let mut setup = setup(8180)?;
        setup.settings.api.enabled = false;
        let remote = Remote::new(&setup.paths, &setup.settings, holder());
        let failed = failure_of(remote.call("GET", "/api/v1/status", None));
        assert_eq!(failed.code, exit::BUSY);
        assert!(
            failed.message.contains("holds the bridge"),
            "{}",
            failed.message
        );
        Ok(())
    }
}
