//! Starting and stopping the service: everything the desktop app does
//! without a window, and what `tower-bridge-cli run` and its terminal UI
//! run.

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use tower_bridge_core::acquisition::{self, AcqConfig, Acquisition};
use tower_bridge_core::bus::SystemClock;
use tower_bridge_core::model::DeviceState;
use tower_bridge_core::store::Store;
use tracing::{error, info, warn};

use crate::api::ApiController;
use crate::hub::{self, HubMsg};
use crate::lock::{Holder, InstanceLock};
use crate::observer::Observer;
use crate::paths::Paths;
use crate::settings::Settings;
use crate::state::{ApiState, MqttState, ServiceState};

/// How much of the service runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Everything the desktop app does: recording, alerts, MQTT and the
    /// API server, as the settings say.
    Full,
    /// A short command: the bridge only. Nothing is recorded, published or
    /// served, and the settings are only read.
    Session,
}

pub struct ServiceConfig {
    pub paths: Paths,
    pub mode: Mode,
    pub simulated: bool,
    /// Program name and version: "tower-bridge" or "tower-bridge-cli".
    pub program: String,
    pub version: String,
    pub observer: Arc<dyn Observer>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("{0} is already running with the data folder {1}")]
    AlreadyRunning(Holder, std::path::PathBuf),
    #[error("cannot use the data folder {0}: {1}")]
    DataDir(std::path::PathBuf, std::io::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// The running service; stopped by `shutdown` (or when dropped, briefly).
pub struct Service {
    state: Arc<ServiceState>,
    acquisition: Mutex<Option<Acquisition>>,
    hub: Mutex<Option<JoinHandle<()>>>,
    /// Settings were created on this start.
    pub first_run: bool,
    /// Held by a full instance; `None` in a session, or where the folder
    /// cannot hold a lock file.
    _lock: Option<InstanceLock>,
}

impl std::ops::Deref for Service {
    type Target = ServiceState;

    fn deref(&self) -> &ServiceState {
        &self.state
    }
}

impl Service {
    pub fn start(config: ServiceConfig) -> Result<Self, StartError> {
        let paths = config.paths;
        paths
            .create()
            .map_err(|e| StartError::DataDir(paths.data_dir.clone(), e))?;
        let full = config.mode == Mode::Full;
        // A session takes no lock: an instance starting meanwhile waits for
        // the bridge instead of refusing to start (the app at login next to
        // a script calling `status`).
        // A full instance finds out by taking the lock (which retries past
        // another program's probe); a probe of its own could be the one
        // that collides.
        if !full && let Some(holder) = InstanceLock::holder(&paths.lock_file()) {
            return Err(StartError::AlreadyRunning(holder, paths.data_dir.clone()));
        }
        let lock = match full.then(|| InstanceLock::acquire(&paths.lock_file(), &config.program)) {
            None => None,
            Some(Ok(Ok(lock))) => Some(lock),
            Some(Ok(Err(holder))) => {
                return Err(StartError::AlreadyRunning(holder, paths.data_dir.clone()));
            }
            // A folder without room for the lock (read-only) still runs, as
            // before there was a lock.
            Some(Err(e)) => {
                warn!("cannot lock the data folder, not checking for another instance: {e}");
                None
            }
        };
        info!(
            "{} {} starting (data: {}{}{})",
            config.program,
            config.version,
            paths.data_dir.display(),
            if paths.portable { ", portable" } else { "" },
            if config.simulated {
                ", simulated bridge"
            } else {
                ""
            },
        );

        // A session only reads: `load` may back the file up or move it aside.
        let (settings, first_run) = if full {
            Settings::load(&paths.settings_file())
        } else {
            (Settings::read(&paths.settings_file()), false)
        };
        // Persist defaults added by newer versions (and the generated API token).
        if full && let Err(e) = settings.save(&paths.settings_file()) {
            error!("cannot write settings: {e}");
        }
        let settings = Arc::new(settings);

        let store = match full.then(|| Store::open_or_replace(&paths.db_file())) {
            None => None,
            Some(opened) => match opened {
                Ok((mut s, aside)) => {
                    if let Some(aside) = aside {
                        warn!(
                            "the database was damaged; moved to {} and started anew",
                            aside.display()
                        );
                    }
                    if config.simulated {
                        seed_simulated_history(&mut s, settings.sample_interval_ms);
                    }
                    Some(s)
                }
                Err(e) => {
                    error!("cannot open the database, history is disabled: {e}");
                    None
                }
            },
        };

        let (acq_tx, acq_rx) = crossbeam_channel::unbounded();
        let (hub_tx, hub_rx) = crossbeam_channel::unbounded();
        let (mqtt_cmd_tx, mqtt_cmd_rx) = crossbeam_channel::unbounded();
        let opener = if config.simulated {
            acquisition::simulated_opener()
        } else {
            acquisition::hardware_opener(settings.backend)
        };
        let acq = Acquisition::spawn(
            AcqConfig {
                interval: Duration::from_millis(settings.sample_interval_ms),
                channel: settings.i2c_channel,
                climate_r1: settings.climate_r1,
                state_dir: Some(paths.data_dir.clone()),
                read_input_c: settings.io.read_input_c,
            },
            opener,
            Box::new(SystemClock::new()),
            acq_tx,
        )?;

        let state = Arc::new_cyclic(|me| ServiceState {
            settings: RwLock::new(settings.clone()),
            settings_lock: Mutex::new(()),
            latest: RwLock::new(Vec::new()),
            device: RwLock::new(DeviceState::Searching),
            relay: RwLock::new(None),
            nfc: RwLock::new(None),
            gps: RwLock::new(None),
            io: RwLock::new(None),
            alerts: RwLock::new(Vec::new()),
            mqtt: RwLock::new(MqttState::Disabled),
            api: RwLock::new(ApiState::Disabled),
            paths,
            mode: config.mode,
            simulated: config.simulated,
            program: config.program,
            version: config.version,
            acq_tx: acq.sender(),
            hub_tx: hub_tx.clone(),
            observer: config.observer,
            api_server: ApiController::default(),
            me: me.clone(),
        });
        state.apply_api();
        crate::control::spawn_mqtt_commands(state.clone(), mqtt_cmd_rx)?;
        let hub = hub::spawn(state.clone(), acq_rx, hub_rx, store, mqtt_cmd_tx)?;
        let _ = hub_tx.send(HubMsg::Init);
        Ok(Self {
            state,
            acquisition: Mutex::new(Some(acq)),
            hub: Mutex::new(Some(hub)),
            first_run,
            _lock: lock,
        })
    }

    pub fn state(&self) -> &Arc<ServiceState> {
        &self.state
    }

    /// Stop the threads: MQTT says goodbye, the sensors' state is saved,
    /// the LED goes off and the bridge is closed. Waits up to `timeout`.
    pub fn shutdown(&self, timeout: Duration) {
        let _ = self.state.hub_tx.send(HubMsg::Shutdown);
        self.state.stop_api();
        if let Some(acq) = self.acquisition.lock().take() {
            acq.shutdown(timeout);
        }
        if let Some(hub) = self.hub.lock().take() {
            let deadline = std::time::Instant::now() + timeout;
            while !hub.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        info!("stopped");
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if self.acquisition.lock().is_some() {
            self.shutdown(Duration::from_secs(1));
        }
    }
}

/// Development aid: with `TOWER_BRIDGE_SEED_DAYS=<n>` in simulation mode,
/// fill an empty database with `n` days of generated readings.
fn seed_simulated_history(store: &mut Store, interval_ms: u64) {
    let Some(days) = std::env::var("TOWER_BRIDGE_SEED_DAYS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|d| (1..=400).contains(d))
    else {
        return;
    };
    if !matches!(tower_bridge_core::store::first_ts(store.conn()), Ok(None)) {
        return;
    }
    let step = i64::try_from(interval_ms.max(2_000)).unwrap_or(i64::MAX);
    let now = tower_bridge_core::acquisition::unix_ms();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    };
    let mut batch = Vec::with_capacity(10_000);
    let mut ts = now - days * 86_400_000;
    while ts < now {
        // The simulated Climate Module on channel 0 and tags on channel 1.
        for channel in [0u8, 1] {
            let n = [noise(), noise(), noise(), noise()];
            let wall = ts as f64 / 1000.0;
            let mut values = tower_bridge_core::bus::mock::simulated_values(
                wall - 1800.0 * f64::from(channel),
                n,
            );
            if channel == 1 {
                values.temperature = values.temperature.map(|t| t - 3.5);
                values.humidity = values.humidity.map(|h| (h + 9.0).min(100.0));
                values.illuminance = values.illuminance.map(|l| l * 1.8);
                values.pressure = values.pressure.map(|p| p + 12.0);
            }
            batch.push(tower_bridge_core::model::Reading {
                ts,
                device: "SIMULATED".into(),
                channel,
                sensor: None,
                values,
                altitude: None,
            });
            // The Humidity and Temperature Tags next to the Climate Module.
            if channel == 0 {
                let beside = tower_bridge_core::bus::mock::simulated_beside(values);
                for (sensor, values) in [
                    ("sht20-40", beside),
                    (
                        "tmp112-48",
                        tower_bridge_core::model::Values {
                            humidity: None,
                            ..beside
                        },
                    ),
                ] {
                    batch.push(tower_bridge_core::model::Reading {
                        ts,
                        device: "SIMULATED".into(),
                        channel,
                        sensor: Some(sensor.into()),
                        values,
                        altitude: None,
                    });
                }
            }
        }
        if batch.len() == 10_000 {
            let _ = store.insert_many(&batch);
            batch.clear();
        }
        ts += step;
    }
    let _ = store.insert_many(&batch);
    info!("seeded {days} days of simulated history");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observer::Silent;
    use tower_bridge_core::sensor_module::{
        InputStatus, IoChange, Pull, Revision, SensorModuleInfo,
    };

    /// Remembers what the service reported of the Sensor Module.
    #[derive(Default)]
    struct IoRecorder(Mutex<Vec<Option<SensorModuleInfo>>>);

    impl Observer for IoRecorder {
        fn io(&self, _state: &ServiceState, io: Option<&SensorModuleInfo>) {
            self.0.lock().push(io.cloned());
        }
    }

    /// Whether `done` came true within 10 s.
    fn wait_until(done: impl Fn() -> bool) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !done() {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// The Sensor Module state once `ok` holds, or the last one seen.
    fn wait_for_io(
        state: &ServiceState,
        ok: impl Fn(&SensorModuleInfo) -> bool,
    ) -> Option<SensorModuleInfo> {
        wait_until(|| state.io.read().as_ref().is_some_and(&ok));
        state.io.read().clone()
    }

    /// What the test broker saw.
    #[derive(Default)]
    struct Seen {
        /// Topic, payload and retain flag of every PUBLISH.
        published: Vec<(String, String, bool)>,
        /// Every topic filter the client subscribed to.
        subscriptions: Vec<String>,
    }

    /// A one-client MQTT 3.1.1 broker: it answers CONNECT, SUBSCRIBE and
    /// PINGREQ, records what the client publishes and can send it a message.
    struct Broker {
        port: u16,
        seen: Arc<Mutex<Seen>>,
        client: Arc<Mutex<Option<std::net::TcpStream>>>,
        /// Set when the broker is dropped, so that its thread ends.
        stop: Arc<std::sync::atomic::AtomicBool>,
    }

    fn read_packet(stream: &mut std::net::TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
        use std::io::Read;
        let mut head = [0u8; 1];
        stream.read_exact(&mut head)?;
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
        Ok((head[0], body))
    }

    impl Broker {
        fn start() -> std::io::Result<Broker> {
            use std::io::Write;
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let port = listener.local_addr()?.port();
            let seen = Arc::new(Mutex::new(Seen::default()));
            let client = Arc::new(Mutex::new(None));
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (record, link, ending) = (seen.clone(), client.clone(), stop.clone());
            // One client at a time; it may come back after being dropped.
            std::thread::spawn(move || {
                while let Ok((mut stream, _)) = listener.accept() {
                    // The connection of `Drop`, which only wakes this thread.
                    if ending.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    *link.lock() = stream.try_clone().ok();
                    let answer = |packet: &[u8]| {
                        if let Some(w) = link.lock().as_mut() {
                            let _ = w.write_all(packet);
                        }
                    };
                    while let Ok((kind, body)) = read_packet(&mut stream) {
                        match kind & 0xF0 {
                            0x10 => answer(&[0x20, 2, 0, 0]),
                            0x30 => {
                                let tlen = usize::from(u16::from_be_bytes([body[0], body[1]]));
                                record.lock().published.push((
                                    String::from_utf8_lossy(&body[2..2 + tlen]).into_owned(),
                                    String::from_utf8_lossy(&body[2 + tlen..]).into_owned(),
                                    kind & 1 == 1,
                                ));
                            }
                            0x80 => {
                                // After the packet id: (filter, requested QoS) pairs.
                                let mut at = 2;
                                while at + 2 <= body.len() {
                                    let len =
                                        usize::from(u16::from_be_bytes([body[at], body[at + 1]]));
                                    let filter = &body[at + 2..at + 2 + len];
                                    record
                                        .lock()
                                        .subscriptions
                                        .push(String::from_utf8_lossy(filter).into_owned());
                                    at += 2 + len + 1;
                                }
                                answer(&[0x90, 3, body[0], body[1], 0]);
                            }
                            0xC0 => answer(&[0xD0, 0]),
                            0xE0 => break,
                            _ => {}
                        }
                    }
                }
            });
            Ok(Broker {
                port,
                seen,
                client,
                stop,
            })
        }

        /// A message (not retained) from the broker to the client.
        fn send(&self, topic: &str, payload: &str) {
            use std::io::Write;
            let mut packet = vec![0x30, (2 + topic.len() + payload.len()) as u8];
            packet.extend_from_slice(&(topic.len() as u16).to_be_bytes());
            packet.extend_from_slice(topic.as_bytes());
            packet.extend_from_slice(payload.as_bytes());
            if let Some(w) = self.client.lock().as_mut() {
                let _ = w.write_all(&packet);
            }
        }

        /// Hang up on the client, which connects again by itself.
        fn drop_client(&self) {
            if let Some(w) = self.client.lock().take() {
                let _ = w.shutdown(std::net::Shutdown::Both);
            }
        }

        /// The last payload published on `topic`, and whether it was retained.
        fn last(&self, topic: &str) -> Option<(String, bool)> {
            let seen = self.seen.lock();
            let (_, payload, retain) = seen.published.iter().rev().find(|(t, _, _)| t == topic)?;
            Some((payload.clone(), *retain))
        }

        fn publishes_on(&self, topic: &str, payload: &str) -> bool {
            self.last(topic).is_some_and(|(p, _)| p == payload)
        }
    }

    /// Ends the broker's thread, which would otherwise wait in `accept` (and
    /// keep its port) for the rest of the test process: one per test.
    impl Drop for Broker {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            // A client still connected keeps the thread in its read loop;
            // a connection of its own wakes it from `accept`.
            self.drop_client();
            let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
        }
    }

    /// A service that publishes to `broker` under `ext`.
    fn mqtt_service(
        dir: &std::path::Path,
        broker: &Broker,
        allow_control: bool,
    ) -> Result<Service, Box<dyn std::error::Error>> {
        std::fs::write(
            dir.join("settings.json"),
            format!(
                r#"{{"version": 6, "mqtt": {{"enabled": true, "host": "127.0.0.1",
                "port": {}, "topic_prefix": "ext", "allow_control": {allow_control}}}}}"#,
                broker.port
            ),
        )?;
        Ok(Service::start(config(dir, Mode::Full))?)
    }

    fn config(dir: &std::path::Path, mode: Mode) -> ServiceConfig {
        ServiceConfig {
            paths: Paths {
                data_dir: dir.to_path_buf(),
                portable: false,
                custom: true,
            },
            mode,
            simulated: true,
            program: "test".into(),
            version: "0".into(),
            observer: Arc::new(Silent),
        }
    }

    #[test]
    fn a_session_does_not_keep_the_service_out() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        // A short command runs; the app starts at login meanwhile.
        let session = Service::start(config(dir.path(), Mode::Session))?;
        let full = Service::start(config(dir.path(), Mode::Full))?;
        // Next to the service, neither a session nor a second service starts:
        // commands go through its API instead.
        assert!(matches!(
            Service::start(config(dir.path(), Mode::Session)),
            Err(StartError::AlreadyRunning(..))
        ));
        assert!(matches!(
            Service::start(config(dir.path(), Mode::Full)),
            Err(StartError::AlreadyRunning(..))
        ));
        session.shutdown(Duration::from_secs(2));
        full.shutdown(Duration::from_secs(2));
        Ok(())
    }

    #[test]
    fn a_session_only_reads_the_settings() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.json");
        std::fs::write(&file, "not json")?;
        let session = Service::start(config(dir.path(), Mode::Session))?;
        session.shutdown(Duration::from_secs(2));
        assert_eq!(
            std::fs::read_to_string(&file)?,
            "not json",
            "neither moved nor rewritten"
        );
        assert!(
            !dir.path().join("tower-bridge.db").exists(),
            "nothing recorded"
        );
        Ok(())
    }

    #[test]
    fn a_session_reaches_the_simulated_sensor_module() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let seen = Arc::new(IoRecorder::default());
        let mut cfg = config(dir.path(), Mode::Session);
        cfg.observer = seen.clone();
        let session = Service::start(cfg)?;

        // Found by the acquisition, kept in the state, reported to the
        // front end; input C is off until the setting turns it on.
        let found = wait_for_io(&session, |_| true).ok_or("no Sensor Module found")?;
        assert_eq!(found.channel, 0);
        assert_eq!(found.address, 0x3E);
        assert_eq!(found.revision, Revision::R1_1);
        assert_eq!(found.vdd, Some(false));
        assert_eq!((found.a, found.b), (Pull::Off, Pull::Off));
        assert_eq!((found.c, found.c_status), (None, InputStatus::Disabled));
        assert!(
            wait_until(|| seen.0.lock().iter().any(|i| i.as_ref() == Some(&found))),
            "the observer heard of it"
        );

        // A command comes back with the new state, which the hub then keeps
        // and reports.
        let set = session.set_io(IoChange {
            vdd: Some(true),
            a: Some(Pull::PullUp4k7),
            b: Some(Pull::PullUp56r),
        })?;
        assert_eq!(set.vdd, Some(true));
        assert_eq!((set.a, set.b), (Pull::PullUp4k7, Pull::PullUp56r));
        let kept = wait_for_io(&session, |i| i == &set).ok_or("the state was lost")?;
        assert_eq!(kept, set);
        assert!(
            wait_until(|| seen.0.lock().last() == Some(&Some(set.clone()))),
            "the observer heard of the change"
        );

        // What is not named stays as it is.
        let only_b = session.set_io(IoChange {
            b: Some(Pull::Off),
            ..IoChange::default()
        })?;
        assert_eq!(only_b.vdd, Some(true));
        assert_eq!((only_b.a, only_b.b), (Pull::PullUp4k7, Pull::Off));
        session.shutdown(Duration::from_secs(2));
        Ok(())
    }

    #[test]
    fn the_setting_for_input_c_reaches_the_acquisition() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        // On from the first start: the service hands the setting over.
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"version": 6, "io": {"read_input_c": true}}"#,
        )?;
        let session = Service::start(config(dir.path(), Mode::Session))?;
        let io = wait_for_io(&session, |i| i.c_status == InputStatus::Ok);
        assert_eq!(io.map(|i| i.c_status), Some(InputStatus::Ok));
        session.shutdown(Duration::from_secs(2));

        // Changed while running: the service tells the acquisition, which
        // starts and stops reading at once.
        let dir = tempfile::tempdir()?;
        let full = Service::start(config(dir.path(), Mode::Full))?;
        let io = wait_for_io(&full, |_| true).ok_or("no Sensor Module found")?;
        assert_eq!(io.c_status, InputStatus::Disabled);
        full.update_settings(|s| s.io.read_input_c = true)?;
        let io = wait_for_io(&full, |i| i.c_status == InputStatus::Ok);
        assert_eq!(io.map(|i| i.c_status), Some(InputStatus::Ok));
        full.update_settings(|s| s.io.read_input_c = false)?;
        let io = wait_for_io(&full, |i| i.c_status == InputStatus::Disabled);
        assert_eq!(
            io.map(|i| (i.c_status, i.c)),
            Some((InputStatus::Disabled, None))
        );
        full.shutdown(Duration::from_secs(2));
        Ok(())
    }
    #[test]
    fn the_sensor_module_reaches_the_broker_and_takes_its_commands()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let broker = Broker::start()?;
        let full = mqtt_service(dir.path(), &broker, true)?;

        // Retained values, once connected (input C is off: no topic).
        assert!(
            wait_until(|| ["vdd", "a", "b"]
                .iter()
                .all(|t| broker.last(&format!("ext/io/0/{t}")).is_some())),
            "the module's state reached the broker"
        );
        assert_eq!(broker.last("ext/io/0/vdd"), Some(("false".into(), true)));
        assert_eq!(broker.last("ext/io/0/a"), Some(("off".into(), true)));
        assert_eq!(broker.last("ext/io/0/b"), Some(("off".into(), true)));
        assert_eq!(broker.last("ext/io/0/c"), None);

        // A change from anywhere else follows.
        full.set_io(IoChange {
            a: Some(Pull::PullUp4k7),
            ..IoChange::default()
        })?;
        assert!(
            wait_until(|| broker.publishes_on("ext/io/0/a", "4k7")),
            "the change was published"
        );

        // A live command from the broker changes the output, and the new
        // state comes back as a retained value.
        assert!(
            wait_until(|| broker.seen.lock().subscriptions.len() == 2),
            "subscribed to both command filters"
        );
        assert_eq!(
            broker.seen.lock().subscriptions,
            vec!["ext/relay/+/+", "ext/io/+/+/set"]
        );
        broker.send("ext/io/0/b/set", "56R");
        let io = wait_for_io(&full, |i| i.b == Pull::PullUp56r).ok_or("no state")?;
        assert_eq!((io.a, io.b), (Pull::PullUp4k7, Pull::PullUp56r));
        assert!(wait_until(|| broker.publishes_on("ext/io/0/b", "56r")));
        // A broker that lost its retained values (it restarted): the client
        // reconnects, and everything goes out again, changed or not.
        broker.seen.lock().published.clear();
        broker.drop_client();
        assert!(
            wait_until(|| ["vdd", "a", "b"]
                .iter()
                .all(|t| broker.last(&format!("ext/io/0/{t}")).is_some())),
            "published again after reconnecting"
        );
        assert_eq!(broker.last("ext/io/0/a"), Some(("4k7".into(), true)));
        assert_eq!(broker.last("ext/io/0/b"), Some(("56r".into(), true)));
        // R1.1 switches VDD; a burst names several outputs.
        broker.send("ext/io/0/vdd/set", "true");
        broker.send("ext/io/0/a/set", "off");
        let io =
            wait_for_io(&full, |i| i.vdd == Some(true) && i.a == Pull::Off).ok_or("no state")?;
        assert_eq!(io.b, Pull::PullUp56r);
        // A channel without the module is no one's command.
        broker.send("ext/io/1/b/set", "off");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            full.state().io.read().as_ref().map(|i| i.b),
            Some(Pull::PullUp56r)
        );
        full.shutdown(Duration::from_secs(2));
        Ok(())
    }

    #[test]
    fn commands_over_mqtt_need_the_permission() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let broker = Broker::start()?;
        let full = mqtt_service(dir.path(), &broker, false)?;
        assert!(
            wait_until(|| broker.last("ext/io/0/a").is_some()),
            "connected and publishing"
        );
        assert!(
            broker.seen.lock().subscriptions.is_empty(),
            "no command topics without the permission"
        );
        // Not even a message the broker sends anyway is carried out.
        broker.send("ext/io/0/a/set", "4k7");
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(
            full.state().io.read().as_ref().map(|i| i.a),
            Some(Pull::Off)
        );
        full.shutdown(Duration::from_secs(2));
        Ok(())
    }
}
