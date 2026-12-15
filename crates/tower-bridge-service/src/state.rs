//! The service's shared state: what is measured and connected now.

use std::sync::{Arc, Weak};

use crossbeam_channel::Sender;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tower_bridge_core::acquisition::{self, AcqConfig, AcqEvent, Acquisition};
use tower_bridge_core::alerts::ActiveAlert;
use tower_bridge_core::api::{ApiEvent, broadcast};
use tower_bridge_core::bus::SystemClock;
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{DeviceState, Reading};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;

use crate::api::ApiController;
use crate::hub::HubMsg;
use crate::observer::Observer;
use crate::paths::Paths;
use crate::remote::Client;
use crate::service::Mode;
use crate::settings::{RemoteBridge, Settings};
use crate::source::{self, RemoteSettings};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MqttState {
    Disabled,
    /// Connecting to the broker, or again after it dropped; `error` says why
    /// the last attempt failed.
    #[serde(rename_all = "snake_case")]
    Connecting {
        address: String,
        error: Option<String>,
    },
    /// Publishing to the broker.
    #[serde(rename_all = "snake_case")]
    Connected {
        address: String,
    },
    /// Cannot connect at all (`no_host`: no broker set).
    #[serde(rename_all = "snake_case")]
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ApiState {
    Disabled,
    #[serde(rename_all = "snake_case")]
    Running {
        /// Listening address, e.g. `127.0.0.1:8180` or `0.0.0.0:8180`.
        address: String,
        /// URL usable from this computer.
        url: String,
        /// SHA-256 of the HTTPS certificate, when the network gets HTTPS.
        fingerprint: Option<String>,
    },
    #[serde(rename_all = "snake_case")]
    Error {
        port: u16,
        message: String,
    },
}

pub struct ServiceState {
    pub(crate) settings: RwLock<Arc<Settings>>,
    /// Held across read, change, save and swap of the settings, so changes
    /// from the front end, the API and MQTT never overwrite each other.
    pub(crate) settings_lock: Mutex<()>,
    /// The latest reading of each I2C channel and further sensor, in channel order.
    pub latest: RwLock<Vec<Reading>>,
    pub device: RwLock<DeviceState>,
    /// Detected Relay Module, if any.
    pub relay: RwLock<Option<RelayInfo>>,
    pub nfc: RwLock<Option<NfcInfo>>,
    pub gps: RwLock<Option<GpsInfo>>,
    pub alerts: RwLock<Vec<ActiveAlert>>,
    pub mqtt: RwLock<MqttState>,
    pub api: RwLock<ApiState>,
    pub paths: Paths,
    pub mode: Mode,
    pub simulated: bool,
    /// Program name and version, for the API and the lock file.
    pub program: String,
    pub version: String,
    /// The acquisition thread or the remote follower, and the hub's event sender.
    pub(crate) source: Mutex<Option<(Acquisition, Sender<AcqEvent>)>>,
    /// The remote bridge's alert limits and interval, once it answered.
    pub(crate) remote_settings: RwLock<Option<RemoteSettings>>,
    pub(crate) remote_bridge: bool,
    pub(crate) hub_tx: Sender<HubMsg>,
    pub(crate) observer: Arc<dyn Observer>,
    pub(crate) api_server: ApiController,
    pub(crate) events: broadcast::Sender<ApiEvent>,
    /// This state itself, for the API server's backend.
    pub(crate) me: Weak<ServiceState>,
}

impl ServiceState {
    pub fn settings(&self) -> Arc<Settings> {
        self.settings.read().clone()
    }

    /// Keep `r` as the latest reading of its channel.
    pub fn set_latest(&self, r: Reading) {
        let mut latest = self.latest.write();
        match latest.binary_search_by(|x| (x.channel, &x.sensor_id).cmp(&(r.channel, &r.sensor_id)))
        {
            Ok(i) => latest[i] = r,
            Err(i) => latest.insert(i, r),
        }
    }

    pub(crate) fn observer(&self) -> &dyn Observer {
        self.observer.as_ref()
    }

    pub(crate) fn emit(&self, e: ApiEvent) {
        // An error only means that no stream is open.
        let _ = self.events.send(e);
    }

    pub fn is_remote(&self, settings: &Settings) -> bool {
        self.remote_bridge && settings.bridge.selected().is_some()
    }

    /// The remote bridge's API, when the settings follow one.
    pub fn remote(&self) -> Option<Client> {
        let settings = self.settings();
        let r = settings.bridge.selected().filter(|_| self.remote_bridge)?;
        Some(client(r))
    }

    /// Whether the change needs another source.
    pub(crate) fn source_changed(&self, old: &Settings, new: &Settings) -> bool {
        self.is_remote(old) != self.is_remote(new)
            || (self.is_remote(new)
                && old.bridge.selected().map(connection) != new.bridge.selected().map(connection))
    }

    pub(crate) fn spawn_source(
        &self,
        settings: &Settings,
        events: Sender<AcqEvent>,
    ) -> std::io::Result<()> {
        if self.is_remote(settings)
            && let Some(r) = settings.bridge.selected()
        {
            let acq = source::spawn_remote(client(r), self.me.clone(), events.clone())?;
            *self.source.lock() = Some((acq, events));
            return Ok(());
        }
        let opener = if self.simulated {
            acquisition::simulated_opener()
        } else {
            acquisition::hardware_opener(settings.backend)
        };
        let acq = Acquisition::spawn(
            AcqConfig {
                interval: std::time::Duration::from_millis(settings.sample_interval_ms),
                channel: settings.i2c_channel,
                state_dir: Some(self.paths.data_dir.clone()),
            },
            opener,
            Box::new(SystemClock::new()),
            events.clone(),
        )?;
        *self.source.lock() = Some((acq, events));
        Ok(())
    }
}

fn client(r: &RemoteBridge) -> Client {
    Client::new(&r.address, &r.token, r.tls.then(|| r.fingerprint.clone()))
}

/// What the connection to a remote bridge depends on; a new name alone keeps it.
fn connection(r: &RemoteBridge) -> (&str, &str, bool, &str) {
    (&r.address, &r.token, r.tls, &r.fingerprint)
}
