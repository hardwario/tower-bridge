//! Local API server (REST, Prometheus metrics, MCP): lifecycle and the
//! backend that serves the service's state. The server can be stopped and
//! re-bound at runtime.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use tower_bridge_core::acquisition::{AcqError, RescanOutcome};
use tower_bridge_core::alerts::{ActiveAlert, AlertRules};
use tower_bridge_core::api::{
    ApiBackend, ApiError, ApiEvent, ApiInfo, ApiServer, Policy, RuleChange, broadcast, stdio, tls,
};
use tower_bridge_core::model::{DeviceState, Metric, Reading};
use tower_bridge_core::nfc::{NfcInfo, ndef_tlv};
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::store::{self, AlertLogEntry, CsvOptions, History, HistoryQuery};
use tracing::warn;

use crate::lock::InstanceLock;
use crate::mdns::Announcer;
use crate::paths::Paths;
use crate::service::Mode;
use crate::settings::{Settings, TemperatureUnit};
use crate::state::{ApiState, ServiceState};

#[derive(Default)]
pub(crate) struct ApiController {
    server: Mutex<Option<((SocketAddr, bool), ApiServer)>>,
    announcer: Mutex<Option<(u16, Announcer)>>,
}

/// Where the server listens with these settings.
pub fn bind_addr(settings: &Settings) -> SocketAddr {
    let ip = if settings.api.allow_lan {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    } else {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    };
    SocketAddr::new(ip, settings.api.port)
}

/// The address of the interface this computer reaches the network through.
pub fn lan_address() -> Option<Ipv4Addr> {
    // Connecting a UDP socket only picks the route; nothing is sent.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

impl ServiceState {
    /// Start, stop or re-bind the server to match the settings. Token, MCP
    /// and control switches are read live and need no restart. HTTPS uses the
    /// certificate in the data folder, created on its first use.
    pub(crate) fn apply_api(&self) {
        let settings = self.settings();
        let serve = settings.api.enabled && self.mode == Mode::Full && !self.is_remote(&settings);
        let desired = serve.then(|| {
            (
                bind_addr(&settings),
                settings.api.allow_lan && settings.api.tls,
            )
        });
        let mut guard = self.api_server.server.lock();
        let current = guard.as_ref().map(|(key, _)| *key);
        if current == desired && !matches!(*self.api.read(), ApiState::Error { .. }) {
            let port = guard.as_ref().map(|(_, server)| server.local_addr().port());
            drop(guard);
            self.announce(&settings, port);
            return;
        }
        if let Some((_, mut server)) = guard.take() {
            self.write_api_port(None);
            server.stop();
        }
        let mut listening = None;
        let state = match desired {
            None => ApiState::Disabled,
            Some((addr, https)) => {
                let backend = Arc::new(Backend {
                    state: self.me.clone(),
                });
                let started = https
                    .then(|| {
                        tls::load_or_create(&self.paths.api_cert_file(), &self.paths.api_key_file())
                    })
                    .transpose()
                    .and_then(|identity| {
                        let fingerprint = identity.as_ref().map(|i| i.fingerprint.clone());
                        Ok((ApiServer::start(addr, backend, identity)?, fingerprint))
                    });
                match started {
                    Ok((server, fingerprint)) => {
                        let port = server.local_addr().port();
                        listening = Some(port);
                        *guard = Some(((addr, https), server));
                        ApiState::Running {
                            address: addr.to_string(),
                            url: format!("http://127.0.0.1:{port}"),
                            fingerprint,
                        }
                    }
                    Err(e) => {
                        warn!("API server on {addr} did not start: {e}");
                        ApiState::Error {
                            port: addr.port(),
                            message: e.to_string(),
                        }
                    }
                }
            }
        };
        let port = guard.as_ref().map(|(_, server)| server.local_addr().port());
        drop(guard);
        self.write_api_port(listening);
        self.announce(&settings, port);
        *self.api.write() = state.clone();
        self.observer().api(self, &state);
    }

    fn announce(&self, settings: &Settings, port: Option<u16>) {
        let port = port.filter(|_| settings.api.allow_lan && settings.api.announce);
        let mut announcer = self.api_server.announcer.lock();
        if announcer.as_ref().map(|(p, _)| *p) == port {
            return;
        }
        *announcer = None;
        if let Some(port) = port {
            match Announcer::new(port, &self.version) {
                Ok(a) => *announcer = Some((port, a)),
                Err(e) => warn!("mDNS: cannot announce the API server: {e}"),
            }
        }
    }

    pub(crate) fn stop_api(&self) {
        self.api_server.announcer.lock().take();
        self.write_api_port(None);
        if let Some((_, mut server)) = self.api_server.server.lock().take() {
            server.stop();
        }
    }

    pub(crate) fn write_api_port(&self, port: Option<u16>) {
        if self.mode != Mode::Full {
            return;
        }
        let file = self.paths.api_port_file();
        let result = match port {
            Some(port) => std::fs::write(&file, port.to_string()),
            None => std::fs::remove_file(&file).or_else(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Ok(()),
                _ => Err(e),
            }),
        };
        if let Err(e) = result {
            warn!("cannot update {}: {e}", file.display());
        }
    }
}

/// Read from `api-port.txt`; valid only while an instance holds the lock.
pub fn api_port(paths: &Paths) -> Option<u16> {
    std::fs::read_to_string(paths.api_port_file())
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Serves the state; weak, so a running server does not keep it alive.
struct Backend {
    state: Weak<ServiceState>,
}

impl Backend {
    fn state(&self) -> Result<Arc<ServiceState>, ApiError> {
        self.state
            .upgrade()
            .ok_or_else(|| ApiError::Unavailable("shutting down".into()))
    }

    fn reader(&self) -> Result<store::Connection, ApiError> {
        store::open_reader(&self.state()?.paths.db_file())
            .map_err(|e| ApiError::Internal(e.to_string()))
    }
}

impl ApiBackend for Backend {
    fn info(&self) -> ApiInfo {
        let (name, version) = self
            .state
            .upgrade()
            .map(|s| (s.program.clone(), s.version.clone()))
            .unwrap_or_default();
        ApiInfo { name, version }
    }

    fn policy(&self) -> Policy {
        match self.state.upgrade() {
            Some(s) => {
                let s = s.settings();
                Policy {
                    token: s.api.token.clone(),
                    read_token: s.api.read_token.clone(),
                    allow_control: s.api.allow_control,
                    mcp: s.api.mcp,
                    public_dashboard: s.api.public_dashboard,
                }
            }
            None => Policy {
                token: String::new(),
                read_token: String::new(),
                allow_control: false,
                mcp: false,
                public_dashboard: false,
            },
        }
    }

    fn device(&self) -> DeviceState {
        self.state
            .upgrade()
            .map_or(DeviceState::Searching, |s| s.device.read().clone())
    }

    fn latest(&self) -> Vec<Reading> {
        self.state
            .upgrade()
            .map(|s| s.latest.read().clone())
            .unwrap_or_default()
    }

    fn sample_interval_ms(&self) -> u64 {
        self.state
            .upgrade()
            .map_or(20_000, |s| s.settings().sample_interval_ms)
    }

    fn fahrenheit(&self) -> bool {
        self.state
            .upgrade()
            .is_some_and(|s| s.settings().temperature_unit == TemperatureUnit::Fahrenheit)
    }

    fn history(&self, from: i64, to: i64, max_points: usize) -> Result<History, ApiError> {
        let conn = self.reader()?;
        let query = HistoryQuery {
            from,
            to,
            max_points,
            sample_interval_ms: i64::try_from(self.sample_interval_ms()).unwrap_or(i64::MAX),
        };
        store::history(&conn, &query).map_err(|e| ApiError::Internal(e.to_string()))
    }

    fn data_range(&self) -> Result<Option<(i64, i64)>, ApiError> {
        store::data_range(&self.reader()?).map_err(|e| ApiError::Internal(e.to_string()))
    }

    fn csv(&self, from: i64, to: i64, out: &mut dyn std::io::Write) -> Result<(), ApiError> {
        let conn = self.reader()?;
        let settings = self.state()?.settings();
        let opts = CsvOptions {
            fahrenheit: settings.temperature_unit == TemperatureUnit::Fahrenheit,
            sea_level_pa: settings.sea_level_pressure_pa,
        };
        store::write_csv(&conn, from, to, opts, out, |_, _| true)
            .map(|_| ())
            .map_err(|e| ApiError::Internal(e.to_string()))
    }

    fn alert_rules(&self) -> AlertRules {
        self.state
            .upgrade()
            .map(|s| s.settings().alerts.clone())
            .unwrap_or_default()
    }

    fn active_alerts(&self) -> Vec<ActiveAlert> {
        self.state
            .upgrade()
            .map(|s| s.alerts.read().clone())
            .unwrap_or_default()
    }

    fn alert_log(&self, limit: usize) -> Result<Vec<AlertLogEntry>, ApiError> {
        let conn = self.reader()?;
        store::alert_log(&conn, limit).map_err(|e| ApiError::Internal(e.to_string()))
    }

    fn update_alert_rule(
        &self,
        metric: Metric,
        change: RuleChange<'_>,
    ) -> Result<AlertRules, ApiError> {
        let saved = self
            .state()?
            .try_update_settings(|settings| change(settings.alerts.get_mut(metric)))?
            .map_err(|e| ApiError::Internal(format!("cannot save settings: {e}")))?;
        Ok(saved.alerts.clone())
    }

    fn identify(&self) -> Result<(), ApiError> {
        self.state()?.identify().map_err(api_error)
    }

    fn rescan(&self) -> Result<RescanOutcome, ApiError> {
        self.state()?.rescan().map_err(api_error)
    }

    fn relay(&self) -> Option<RelayInfo> {
        self.state.upgrade().and_then(|s| *s.relay.read())
    }

    fn gps(&self) -> Option<tower_bridge_core::gps::GpsInfo> {
        self.state.upgrade().and_then(|s| s.gps.read().clone())
    }

    fn nfc(&self) -> Option<NfcInfo> {
        self.state.upgrade().and_then(|s| s.nfc.read().clone())
    }

    fn write_nfc(&self, url: String) -> Result<NfcInfo, ApiError> {
        // As the tag would hold it: percent-encoding makes it longer.
        ndef_tlv(&url).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        self.state()?.write_nfc_url(url).map_err(api_error)
    }

    fn dashboard_link(
        &self,
        host: Option<String>,
        metrics: &[Metric],
        token: bool,
    ) -> Result<String, ApiError> {
        self.state()?
            .dashboard_link(host.as_deref(), metrics, token)
            .map_err(ApiError::BadRequest)
    }

    fn mqtt(&self) -> serde_json::Value {
        self.state
            .upgrade()
            .and_then(|s| serde_json::to_value(&*s.mqtt.read()).ok())
            .unwrap_or_default()
    }

    fn subscribe(&self) -> Option<broadcast::Receiver<ApiEvent>> {
        self.state.upgrade().map(|s| s.events.subscribe())
    }

    fn set_relay(&self, state: bool) -> Result<RelayInfo, ApiError> {
        self.state()?.set_relay(state).map_err(api_error)
    }

    fn pulse_relay(
        &self,
        state: Option<bool>,
        duration: Option<std::time::Duration>,
    ) -> Result<RelayInfo, ApiError> {
        self.state()?
            .pulse_relay(state, duration)
            .map_err(api_error)
    }
}

fn api_error(e: AcqError) -> ApiError {
    match e {
        AcqError::NotConnected | AcqError::NoRelay | AcqError::NoNfc => {
            ApiError::Unavailable(e.to_string())
        }
        AcqError::Nfc(m) | AcqError::Bus(m) => ApiError::Internal(m),
        AcqError::ControlDisabled => ApiError::Forbidden(e.to_string()),
    }
}

/// MCP over stdin/stdout, forwarding to the running instance's API server
/// (`tower-bridge --mcp-stdio`, `tower-bridge-cli mcp`).
pub fn mcp_stdio(paths: &Paths, info: ApiInfo) -> Result<(), String> {
    let paths = paths.clone();
    let target = move || {
        // Read only: the running instance owns the file.
        let settings = Settings::read(&paths.settings_file());
        stdio::StdioTarget {
            addr: InstanceLock::holder(&paths.lock_file())
                .and(api_port(&paths))
                .map(|port| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)),
            token: settings.api.token,
            allow_control: settings.api.allow_control,
        }
    };
    stdio::run(info, target).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, TcpListener};
    use std::time::{Duration, Instant};

    use tower_bridge_core::api::request;
    use tower_bridge_core::model::Values;
    use tower_bridge_core::store::Store;

    use super::*;
    use crate::observer::Silent;
    use crate::service::{Service, ServiceConfig};

    #[test]
    fn a_url_too_long_once_encoded_is_a_bad_request() {
        let backend = Backend { state: Weak::new() };
        // 200 bytes, but every space takes three on the tag.
        let url = format!("https://example.com/{}", " a".repeat(90));
        assert!(matches!(
            backend.write_nfc(url),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn a_week_of_history_loads_quickly() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let paths = Paths {
            data_dir: dir.path().to_path_buf(),
            portable: false,
            custom: true,
        };
        let to = tower_bridge_core::acquisition::unix_ms();
        let from = to - 7 * 86_400_000;
        let readings: Vec<Reading> = (from..to)
            .step_by(20_000)
            .flat_map(|ts| {
                [0u8, 1].map(|channel| Reading {
                    ts,
                    device: "SN1".into(),
                    channel,
                    values: Values {
                        temperature: Some(20.0 + (ts % 1000) as f64 / 100.0),
                        humidity: Some(40.0),
                        illuminance: Some(300.0),
                        pressure: Some(100_000.0),
                        co2: None,
                        voc: None,
                        eco2: None,
                    },
                    altitude: None,
                    sensor_id: None,
                })
            })
            .collect();
        Store::open(&paths.db_file())?.insert_many(&readings)?;
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let mut settings = Settings::default();
        settings.api.enabled = true;
        settings.api.port = port;
        settings.save(&paths.settings_file())?;
        let service = Service::start(ServiceConfig {
            paths,
            mode: Mode::Full,
            simulated: true,
            program: "test".into(),
            version: "0".into(),
            observer: Arc::new(Silent),
            remote_bridge: false,
        })?;
        let started = Instant::now();
        while !matches!(*service.api.read(), ApiState::Running { .. }) {
            assert!(started.elapsed() < Duration::from_secs(10), "no API server");
            std::thread::sleep(Duration::from_millis(50));
        }
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let get = |path: &str| request(addr, "GET", path, &[], b"", Duration::from_secs(30));

        let t = Instant::now();
        let r = get(&format!(
            "/api/v1/readings?from={from}&to={to}&max_points=900"
        ))?;
        let history_time = t.elapsed();
        assert_eq!(r.status, 200);
        let h: History = serde_json::from_slice(&r.body)?;
        assert!((300..=900).contains(&h.t.len()), "{} points", h.t.len());

        let t = Instant::now();
        let r = get(&format!("/api/v1/readings.csv?from={from}&to={to}"))?;
        let csv_time = t.elapsed();
        assert_eq!(r.status, 200);
        let lines = r.body.iter().filter(|&&b| b == b'\n').count();
        assert_eq!(lines, readings.len() + 1);

        service.shutdown(Duration::from_secs(2));
        assert!(history_time < Duration::from_secs(2), "{history_time:?}");
        assert!(csv_time < Duration::from_secs(5), "{csv_time:?}");
        Ok(())
    }
}
