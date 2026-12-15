//! Tauri commands used by the dashboard.

use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tower_bridge_core::acquisition::{AcqError, RescanOutcome};
use tower_bridge_core::alerts::ActiveAlert;
use tower_bridge_core::api::{Body, read_line};
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{
    DeviceState, Reading, celsius_to_fahrenheit, fahrenheit_to_celsius,
};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::store::{self, AlertLogEntry, CsvOptions, History, HistoryQuery};
use tower_bridge_service::mdns::{self, FoundBridge};
use tower_bridge_service::remote::{Client, RemoteError};

use crate::settings::{Settings, TemperatureUnit};
use crate::state::{ApiState, AppState, MqttState};
use crate::update::{UpdateState, Updates};

#[derive(Debug, Serialize)]
pub struct CmdError {
    /// Machine-readable reason the dashboard can translate (e.g. `notConnected`).
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
    message: String,
}

impl<E: std::fmt::Display> From<E> for CmdError {
    fn from(e: E) -> Self {
        Self {
            code: None,
            message: e.to_string(),
        }
    }
}

fn acq_error(e: AcqError) -> CmdError {
    CmdError {
        code: Some(match e {
            AcqError::NotConnected => "not_connected",
            AcqError::NoRelay => "no_relay",
            AcqError::NoNfc => "no_nfc",
            AcqError::Nfc(_) => "nfc",
            AcqError::Bus(_) => "bus",
            AcqError::ControlDisabled => "control_disabled",
        }),
        message: e.to_string(),
    }
}

fn remote_error(e: RemoteError) -> CmdError {
    let code = match e {
        RemoteError::Status { status: 401, .. } => "unauthorized",
        RemoteError::Io(_) => "unreachable",
        e => return acq_error(e.into()),
    };
    CmdError {
        code: Some(code),
        message: e.to_string(),
    }
}

type CmdResult<T> = Result<T, CmdError>;

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AppInfo {
    version: String,
    data_dir: PathBuf,
    portable: bool,
    simulated: bool,
    os: &'static str,
    /// Supported language of the operating system (for "System" language).
    system_language: crate::i18n::Lang,
    /// Executable for MCP clients that launch `tower-bridge --mcp-stdio`.
    exe_path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Snapshot {
    device: DeviceState,
    relay: Option<RelayInfo>,
    nfc: Option<NfcInfo>,
    gps: Option<GpsInfo>,
    /// The latest reading of each I2C channel.
    latest: Vec<Reading>,
    settings: Settings,
    open_at_login: bool,
    mqtt: MqttState,
    api: ApiState,
    active_alerts: Vec<ActiveAlert>,
    app: AppInfo,
    update: UpdateState,
}

#[tauri::command]
pub fn get_snapshot(app: AppHandle, state: State<'_, AppState>) -> Snapshot {
    Snapshot {
        device: state.device.read().clone(),
        relay: *state.relay.read(),
        nfc: state.nfc.read().clone(),
        gps: state.gps.read().clone(),
        latest: state.latest.read().clone(),
        settings: (*state.shown_settings()).clone(),
        open_at_login: crate::autostart::is_enabled(&app),
        mqtt: state.mqtt.read().clone(),
        api: state.api.read().clone(),
        active_alerts: state.alerts.read().clone(),
        app: AppInfo {
            version: app.package_info().version.to_string(),
            data_dir: state.paths.data_dir.clone(),
            portable: state.paths.portable,
            simulated: state.simulated,
            os: std::env::consts::OS,
            system_language: crate::i18n::Lang::system(),
            exe_path: std::env::var("APPIMAGE").ok().or_else(|| {
                std::env::current_exe()
                    .ok()
                    .map(|p| p.display().to_string())
            }),
        },
        update: app
            .try_state::<Updates>()
            .map(|u| u.state())
            .unwrap_or_default(),
    }
}

/// Time span of the stored readings, for panning through history.
#[derive(Serialize)]
pub struct DataRange {
    first: i64,
    last: i64,
}

#[tauri::command]
pub async fn get_data_range(app: AppHandle) -> CmdResult<Option<DataRange>> {
    let state = app.state::<AppState>();
    if let Some(client) = state.remote() {
        return tauri::async_runtime::spawn_blocking(move || client.data_range())
            .await?
            .map(|r| r.map(|(first, last)| DataRange { first, last }))
            .map_err(remote_error);
    }
    let db = state.paths.db_file();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = store::open_reader(&db)?;
        store::data_range(&conn)
    })
    .await?
    .map(|r| r.map(|(first, last)| DataRange { first, last }))
    .map_err(Into::into)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_history(
    app: AppHandle,
    from: i64,
    to: i64,
    max_points: Option<usize>,
) -> CmdResult<History> {
    let state = app.state::<AppState>();
    let max_points = max_points.unwrap_or(1000).clamp(10, 5000);
    if let Some(client) = state.remote() {
        return tauri::async_runtime::spawn_blocking(move || client.history(from, to, max_points))
            .await?
            .map_err(remote_error);
    }
    let db = state.paths.db_file();
    let interval_ms = i64::try_from(state.settings().sample_interval_ms).unwrap_or(i64::MAX);
    let query = HistoryQuery {
        from,
        to,
        max_points,
        sample_interval_ms: interval_ms,
    };
    tauri::async_runtime::spawn_blocking(move || {
        let conn = store::open_reader(&db)?;
        store::history(&conn, &query)
    })
    .await?
    .map_err(Into::into)
}

#[tauri::command]
pub async fn get_alert_log(app: AppHandle, limit: Option<usize>) -> CmdResult<Vec<AlertLogEntry>> {
    let state = app.state::<AppState>();
    let limit = limit.unwrap_or(50).min(1000);
    if let Some(client) = state.remote() {
        return tauri::async_runtime::spawn_blocking(move || client.alert_log(limit))
            .await?
            .map_err(remote_error);
    }
    let db = state.paths.db_file();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = store::open_reader(&db)?;
        store::alert_log(&conn, limit)
    })
    .await?
    .map_err(Into::into)
}

#[tauri::command]
pub async fn save_settings(app: AppHandle, settings: Settings) -> CmdResult<Settings> {
    // Off the main thread: re-binding the API server waits for its requests.
    let saved = tauri::async_runtime::spawn_blocking(move || {
        app.state::<AppState>().apply_shown_settings(settings)
    })
    .await?
    .map_err(acq_error)?;
    Ok((*saved).clone())
}

#[tauri::command]
pub async fn set_open_at_login(app: AppHandle, enabled: bool) -> CmdResult<bool> {
    tauri::async_runtime::spawn_blocking(move || crate::autostart::set(&app, enabled))
        .await?
        .map_err(|message| CmdError {
            code: None,
            message,
        })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportResult {
    path: PathBuf,
    rows: u64,
}

#[derive(Clone, Serialize)]
struct ExportProgress {
    done: u64,
    total: u64,
}

fn remote_csv(client: &Client, from: i64, to: i64) -> CmdResult<BufReader<Body>> {
    let mut csv = BufReader::new(client.readings_csv(from, to).map_err(remote_error)?);
    if csv.fill_buf()?.is_empty() {
        return Err(CmdError {
            code: Some("no_data"),
            message: "no readings in this range".into(),
        });
    }
    Ok(csv)
}

fn download_csv(
    client: &Client,
    path: &Path,
    from: i64,
    to: i64,
    handle: &AppHandle,
) -> CmdResult<u64> {
    let mut csv = remote_csv(client, from, to)?;
    store::write_atomically(path, |f| -> CmdResult<u64> {
        let mut out = BufWriter::new(f);
        let mut line = String::new();
        let mut lines = 0u64;
        while read_line(&mut csv, &mut line).map_err(|e| remote_error(e.into()))? > 0 {
            out.write_all(line.as_bytes())?;
            line.clear();
            lines += 1;
            if lines.is_multiple_of(10_000) {
                let done = lines - 1;
                let _ = handle.emit("export-progress", ExportProgress { done, total: 0 });
            }
        }
        out.flush()?;
        Ok(lines - 1)
    })
}

#[tauri::command]
pub async fn export_csv(app: AppHandle, from: i64, to: i64) -> CmdResult<Option<ExportResult>> {
    let state = app.state::<AppState>();
    let remote = state.remote();
    let db = state.paths.db_file();
    let settings = state.settings();
    let name = format!(
        "tower-bridge-{}.csv",
        chrono::Local::now().format("%Y%m%d-%H%M")
    );
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<Option<ExportResult>> {
        let Some(path) = handle
            .dialog()
            .file()
            .set_title(crate::i18n::current(&handle).tr().export_title)
            .set_file_name(name)
            .add_filter("CSV", &["csv"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = path.into_path()?;
        if let Some(client) = remote {
            let rows = download_csv(&client, &path, from, to, &handle)?;
            return Ok(Some(ExportResult { path, rows }));
        }
        let conn = store::open_reader(&db)?;
        let opts = CsvOptions {
            fahrenheit: settings.temperature_unit == TemperatureUnit::Fahrenheit,
            sea_level_pa: settings.sea_level_pressure_pa,
        };
        let rows = store::export_to_file(&conn, &path, from, to, opts, |done, total| {
            let _ = handle.emit("export-progress", ExportProgress { done, total });
            true
        })?;
        Ok(Some(ExportResult { path, rows }))
    })
    .await?
}

/// Excel number format for the time column when the UI sends none or an odd one.
const DEFAULT_XLSX_DATETIME: &str = "yyyy-mm-dd hh:mm:ss";

/// Accept a short, single-section Excel number format.
fn xlsx_datetime_format(f: Option<String>) -> String {
    f.filter(|f| {
        !f.is_empty() && f.len() <= 64 && !f.contains(';') && !f.chars().any(char::is_control)
    })
    .unwrap_or_else(|| DEFAULT_XLSX_DATETIME.into())
}

/// Export readings in `[from, to)` as an Excel workbook (localised headers,
/// timestamps in the user's date and time format).
#[tauri::command(rename_all = "snake_case")]
pub async fn export_xlsx(
    app: AppHandle,
    from: i64,
    to: i64,
    datetime_format: Option<String>,
) -> CmdResult<Option<ExportResult>> {
    let state = app.state::<AppState>();
    let remote = state.remote();
    let db = state.paths.db_file();
    let settings = state.settings();
    let name = format!(
        "tower-bridge-{}.xlsx",
        chrono::Local::now().format("%Y%m%d-%H%M")
    );
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<Option<ExportResult>> {
        let tr = crate::i18n::current(&handle).tr();
        let Some(path) = handle
            .dialog()
            .file()
            .set_title(tr.export_title)
            .set_file_name(name)
            .add_filter("Excel", &["xlsx"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = path.into_path()?;
        let fahrenheit = settings.temperature_unit == TemperatureUnit::Fahrenheit;
        let opts = CsvOptions {
            fahrenheit,
            sea_level_pa: settings.sea_level_pressure_pa,
        };
        use tower_bridge_core::model::Metric;
        let labels = store::XlsxLabels {
            datetime_format: xlsx_datetime_format(datetime_format),
            sheet: tr.xlsx_sheet.into(),
            time: tr.xlsx_time.into(),
            time_utc: tr.xlsx_time_utc.into(),
            device: tr.xlsx_device.into(),
            channel: tr.xlsx_channel.into(),
            temperature: format!(
                "{} ({})",
                tr.metric(Metric::Temperature),
                if fahrenheit { "°F" } else { "°C" }
            ),
            humidity: format!("{} (%)", tr.metric(Metric::Humidity)),
            illuminance: format!("{} (lx)", tr.metric(Metric::Illuminance)),
            pressure: format!("{} (hPa)", tr.metric(Metric::Pressure)),
            altitude: format!("{} (m)", tr.altitude),
            co2: format!("{} (ppm)", tr.metric(Metric::Co2)),
            voc: format!("{} (ppb)", tr.metric(Metric::Voc)),
            eco2: format!("{} (ppm)", tr.metric(Metric::Eco2)),
            sensor: tr.xlsx_sensor.into(),
        };
        let progress = |done, total| {
            let _ = handle.emit("export-progress", ExportProgress { done, total });
            true
        };
        if let Some(client) = remote {
            let (csv_fahrenheit, rows) = store::csv_rows(remote_csv(&client, from, to)?)?;
            let read_failed = std::cell::Cell::new(false);
            let rows = rows.map(|r| {
                read_failed.set(matches!(r, Err(store::StoreError::Io(_))));
                r.map(|mut r| {
                    // The bridge writes the temperature in its own unit.
                    if csv_fahrenheit != fahrenheit {
                        r.values[0] = r.values[0].map(if fahrenheit {
                            celsius_to_fahrenheit
                        } else {
                            fahrenheit_to_celsius
                        });
                    }
                    r
                })
            });
            let rows =
                store::write_xlsx(&path, rows, 0, &labels, progress).map_err(|e| match e {
                    store::StoreError::Io(e) if read_failed.get() => remote_error(e.into()),
                    e => e.into(),
                })?;
            return Ok(Some(ExportResult { path, rows }));
        }
        let conn = store::open_reader(&db)?;
        let rows = store::export_xlsx_to_file(&conn, &path, from, to, opts, &labels, progress)?;
        Ok(Some(ExportResult { path, rows }))
    })
    .await?
}

#[tauri::command]
pub async fn send_test_notification(app: AppHandle) -> &'static str {
    // Sent anyway while the answer is still open; only a refusal is news.
    if crate::notify::blocked() {
        return "blocked";
    }
    let tr = crate::i18n::current(&app).tr();
    crate::notify::send(&app, "TOWER Bridge", tr.test_body);
    "sent"
}

/// API servers announced on the network, for the remote bridge setting.
#[tauri::command]
pub async fn find_bridges() -> CmdResult<Vec<FoundBridge>> {
    tauri::async_runtime::spawn_blocking(|| mdns::browse(Duration::from_secs(3)))
        .await?
        .map_err(Into::into)
}

/// Blink the bridge LED; resolves when the blinking has finished.
#[tauri::command]
pub async fn identify_device(app: AppHandle) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().identify())
        .await?
        .map_err(acq_error)
}

/// Switch the Relay Module to `true` or `false`; resolves with its new state.
#[tauri::command]
pub async fn set_relay(app: AppHandle, state: bool) -> CmdResult<RelayInfo> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().set_relay(state))
        .await?
        .map_err(acq_error)
}

/// Open a position on OpenStreetMap in the system browser (the URL is built
/// here: the dashboard cannot open arbitrary addresses).
#[tauri::command]
pub fn open_map(app: AppHandle, latitude: f64, longitude: f64) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return Err(CmdError::from(format!(
            "no position: {latitude}, {longitude}"
        )));
    }
    let url = format!(
        "https://www.openstreetmap.org/?mlat={latitude:.6}&mlon={longitude:.6}#map=17/{latitude:.6}/{longitude:.6}"
    );
    app.opener().open_url(url, None::<&str>)?;
    Ok(())
}

/// Write a URL to the NFC Tag; resolves with what the tag holds afterwards.
#[tauri::command]
pub async fn write_nfc_url(app: AppHandle, url: String) -> CmdResult<NfcInfo> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().write_nfc_url(url))
        .await?
        .map_err(acq_error)
}

/// The address of the interface this computer reaches the network through.
#[tauri::command]
pub fn lan_address() -> Option<std::net::Ipv4Addr> {
    tower_bridge_service::api::lan_address()
}

/// Write the phone dashboard's link at `host` (default: `lan_address`, or the
/// remote bridge's own address while following one), for one I²C channel or
/// all, to the NFC Tag; resolves with what the tag holds afterwards.
#[tauri::command]
pub async fn write_dashboard_link(
    app: AppHandle,
    host: Option<String>,
    channel: Option<u8>,
) -> CmdResult<NfcInfo> {
    // Following a remote bridge, the TOWER and its NFC Tag are over there:
    // the remote writes a link to its own dashboard, with its own address
    // and read-only token, so phones at the tag reach it directly.
    if let Some(client) = app.state::<AppState>().remote() {
        return tauri::async_runtime::spawn_blocking(move || {
            client.write_dashboard_link(host.as_deref(), channel)
        })
        .await?
        .map_err(remote_error);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let url = state.dashboard_link(host.as_deref(), channel)?;
        state.write_nfc_url(url).map_err(acq_error)
    })
    .await?
}

/// Timed relay pulse (defaults: opposite state, configured length);
/// resolves once the relay has switched over.
#[tauri::command(rename_all = "snake_case")]
pub async fn pulse_relay(
    app: AppHandle,
    state: Option<bool>,
    duration_ms: Option<f64>,
) -> CmdResult<RelayInfo> {
    let duration = duration_ms.and_then(tower_bridge_core::relay::pulse_from_ms);
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<AppState>().pulse_relay(state, duration)
    })
    .await?
    .map_err(acq_error)
}

/// Detect the Climate Module again; resolves with what was found.
#[tauri::command]
pub async fn rescan_device(app: AppHandle) -> CmdResult<RescanOutcome> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().rescan())
        .await?
        .map_err(acq_error)
}

#[tauri::command]
pub fn open_data_folder(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(state.paths.data_dir.display().to_string(), None::<&str>)?;
    Ok(())
}

#[tauri::command]
pub fn reveal_file(app: AppHandle, path: PathBuf) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().reveal_item_in_dir(path)?;
    Ok(())
}

/// External pages the dashboard may open (fixed allowlist, no arbitrary URLs).
pub const LINKS: &[(&str, &str)] = &[
    ("docs", "https://docs.hardwario.com/tower/"),
    ("store", "https://www.hardwario.store/"),
    ("academy", "https://hardwario.academy/"),
    (
        "notification_settings",
        "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=com.hardwario.tower-bridge",
    ),
];

/// Ask GitHub for a newer version now; the answer comes as `update-state`.
#[tauri::command]
pub fn check_for_updates(updates: State<'_, Updates>) {
    updates.check_now();
}

/// Open the release page of the newer version found.
#[tauri::command]
pub fn open_release(app: AppHandle) -> CmdResult<()> {
    crate::update::open_release(&app).map_err(CmdError::from)
}

/// Open one of [`LINKS`] in the system browser.
#[tauri::command]
pub fn open_link(app: AppHandle, target: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let url = LINKS
        .iter()
        .find(|(key, _)| *key == target)
        .map(|(_, url)| *url)
        .ok_or_else(|| CmdError::from(format!("unknown link: {target}")))?;
    app.opener().open_url(url, None::<&str>)?;
    Ok(())
}
