//! System tray / menu bar icon.

pub mod render;

use std::sync::Arc;

use parking_lot::Mutex;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tower_bridge_core::alerts::ActiveAlert;
use tower_bridge_core::model::{DeviceErrorKind, DeviceState, Metric, Reading, SensorSource};
use tracing::warn;

use crate::format;
use crate::format::SettingsExt;
use crate::i18n::{Lang, fill};
use crate::settings::{Settings, TemperatureUnit};
use crate::state::MqttState;

const TRAY_ID: &str = "main";

#[allow(dead_code)]
mod icons {
    pub static MAC_ON: &[u8] = include_bytes!("../../icons/tray/mac-template.png");
    pub static MAC_OFF: &[u8] = include_bytes!("../../icons/tray/mac-template-off.png");
    pub static TILES: &[(u32, &[u8], &[u8])] = &[
        (
            16,
            include_bytes!("../../icons/tray/tile-16.png"),
            include_bytes!("../../icons/tray/tile-off-16.png"),
        ),
        (
            20,
            include_bytes!("../../icons/tray/tile-20.png"),
            include_bytes!("../../icons/tray/tile-off-20.png"),
        ),
        (
            24,
            include_bytes!("../../icons/tray/tile-24.png"),
            include_bytes!("../../icons/tray/tile-off-24.png"),
        ),
        (
            32,
            include_bytes!("../../icons/tray/tile-32.png"),
            include_bytes!("../../icons/tray/tile-off-32.png"),
        ),
        (
            40,
            include_bytes!("../../icons/tray/tile-40.png"),
            include_bytes!("../../icons/tray/tile-off-40.png"),
        ),
        (
            48,
            include_bytes!("../../icons/tray/tile-48.png"),
            include_bytes!("../../icons/tray/tile-off-48.png"),
        ),
        (
            64,
            include_bytes!("../../icons/tray/tile-64.png"),
            include_bytes!("../../icons/tray/tile-off-64.png"),
        ),
    ];

    /// Smallest bundled tile at least `size` pixels wide.
    pub fn tile(size: u32, on: bool) -> &'static [u8] {
        let entry = TILES
            .iter()
            .find(|(s, _, _)| *s >= size)
            .unwrap_or(&TILES[TILES.len() - 1]);
        if on { entry.1 } else { entry.2 }
    }
}

/// What the icon currently shows, to skip redundant updates.
#[derive(Clone, Debug, PartialEq, Default)]
struct Shown {
    icon: String,
    title: Option<String>,
    tooltip: String,
    /// Language of the static menu labels.
    lang: Option<Lang>,
    /// Checked, label, enabled.
    mqtt: Option<(bool, String, bool)>,
    /// How many reading lines are in the menu: the first items of `Inner::lines`.
    lines: usize,
    /// The status line is in the menu.
    status: bool,
    /// The newer version in the update item, while that is in the menu.
    update: Option<String>,
}

struct Inner {
    tray: TrayIcon,
    menu: Menu<tauri::Wry>,
    /// The items of the reading lines, made as more lines are needed and
    /// kept; only the first `Shown::lines` are in the menu. Locked only
    /// while `shown` is.
    lines: Mutex<Vec<MenuItem<tauri::Wry>>>,
    status: MenuItem<tauri::Wry>,
    /// "Update Available: 1.0.2…", first in the menu while a newer version is known.
    update: MenuItem<tauri::Wry>,
    open: MenuItem<tauri::Wry>,
    open_at_login: CheckMenuItem<tauri::Wry>,
    mqtt: CheckMenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
    #[allow(dead_code)]
    renderer: Option<render::TileRenderer>,
    shown: Mutex<Shown>,
}

#[derive(Clone)]
pub struct TrayController {
    inner: Arc<Inner>,
}

fn image(bytes: &[u8]) -> Option<Image<'static>> {
    Image::from_bytes(bytes).ok().map(|i| i.to_owned())
}

impl TrayController {
    pub fn build(app: &AppHandle) -> tauri::Result<Self> {
        let none = None::<&str>;
        let status = MenuItem::with_id(app, "status", "Searching for TOWER Bridge…", false, none)?;
        let update = MenuItem::with_id(app, "update", "", true, none)?;
        let open = MenuItem::with_id(app, "open", "Open Dashboard…", true, none)?;
        let open_at_login =
            CheckMenuItem::with_id(app, "open_at_login", "Open at Login", true, false, none)?;
        let mqtt = CheckMenuItem::with_id(app, "mqtt", "MQTT", true, false, none)?;
        let quit = MenuItem::with_id(app, "quit", "Quit TOWER Bridge", true, none)?;
        let menu = Menu::with_items(
            app,
            &[
                &open,
                &PredefinedMenuItem::separator(app)?,
                // The reading lines and, when something is wrong, the
                // status line come here at run time.
                &PredefinedMenuItem::separator(app)?,
                &open_at_login,
                &mqtt,
                &PredefinedMenuItem::separator(app)?,
                &quit,
            ],
        )?;

        let mut builder = TrayIconBuilder::with_id(TRAY_ID)
            .menu(&menu)
            .tooltip("TOWER Bridge")
            .on_menu_event(on_menu_event)
            .on_tray_icon_event(on_tray_icon_event);
        #[cfg(target_os = "macos")]
        {
            if let Some(icon) = image(icons::MAC_OFF) {
                builder = builder.icon_templated(icon);
            }
            builder = builder.show_menu_on_left_click(true);
        }
        #[cfg(not(target_os = "macos"))]
        {
            if let Some(icon) = image(icons::tile(32, false)) {
                builder = builder.icon(icon);
            }
        }
        #[cfg(windows)]
        {
            builder = builder.show_menu_on_left_click(false);
        }
        let tray = builder.build(app)?;

        Ok(Self {
            inner: Arc::new(Inner {
                tray,
                menu,
                lines: Mutex::new(Vec::new()),
                status,
                update,
                open,
                open_at_login,
                mqtt,
                quit,
                renderer: render::TileRenderer::new(),
                shown: Mutex::new(Shown::default()),
            }),
        })
    }

    /// Show the update item for a newer version, or remove it (`None`).
    pub fn set_update(&self, version: Option<String>, lang: Lang) {
        let i = &self.inner;
        let mut shown = i.shown.lock();
        if shown.update == version {
            return;
        }
        if let Some(v) = &version {
            let _ = i
                .update
                .set_text(fill(lang.tr().update_available, &[("version", v)]));
            if shown.update.is_none()
                && let Err(e) = i.menu.insert(&i.update, 0)
            {
                warn!("tray menu update failed: {e}");
            }
        } else {
            let _ = i.menu.remove(&i.update);
        }
        shown.update = version;
    }

    pub fn set_open_at_login(&self, enabled: bool) {
        let _ = self.inner.open_at_login.set_checked(enabled);
    }

    /// The menu flips a check item by itself when clicked: put it back
    /// when the change it asked for failed.
    pub fn set_mqtt_checked(&self, enabled: bool) {
        let _ = self.inner.mqtt.set_checked(enabled);
    }

    pub fn update(
        &self,
        device: &DeviceState,
        latest: &[Reading],
        settings: &Settings,
        alerts: &[ActiveAlert],
        mqtt: &MqttState,
    ) {
        let i = &self.inner;
        let lang = Lang::effective(settings.language);
        let tr = lang.tr();
        let ready = device.is_ready();
        let unit = settings.temperature_unit;
        let dec = settings.decimal(lang);
        let readings: &[Reading] = if ready { latest } else { &[] };
        // The first channel's value goes into the menu bar.
        let value = |m: Metric| readings.iter().find_map(|r| r.values.get(m));

        let lines = reading_lines(device, readings);
        let texts = line_texts(&lines, readings, device.sources(), alerts, unit, lang, dec);
        let newest = readings.iter().max_by_key(|r| r.ts);
        let now = chrono::Utc::now().timestamp_millis();
        let status = status_text(device, newest, settings, lang, now);
        let remote = settings.bridge.selected().map(|r| r.name.as_str());
        if let Some(text) = &status {
            let _ = match remote {
                Some(name) => i.status.set_text(format!("{name} · {text}")),
                None => i.status.set_text(text),
            };
        }

        let summary: Vec<String> = Metric::ALL
            .iter()
            .filter_map(|m| joined(*m, readings, unit, dec))
            .collect();
        let app = match remote {
            Some(name) => format!("TOWER Bridge · {name}"),
            None => "TOWER Bridge".to_string(),
        };
        let tooltip = if summary.is_empty() {
            format!("{app}\n{}", status.as_deref().unwrap_or_default())
        } else {
            format!("{app}\n{}", summary.join(" · "))
        };
        let tray_value = settings.tray_metric.and_then(|m| value(m).map(|v| (m, v)));
        let title = tray_value.map(|(m, v)| format::short(m, v, unit, dec));
        // Checked when MQTT is on, also while it fails: unchecking turns it off.
        let on = settings.mqtt.enabled;
        let label = match mqtt {
            MqttState::Disabled => "MQTT".to_string(),
            MqttState::Error { .. } => format!("MQTT ({})", tr.mqtt_error),
            MqttState::Connected { address } => format!("MQTT ({address})"),
            MqttState::Connecting { .. } => format!("MQTT ({})", tr.mqtt_connecting),
        };
        // A remote bridge publishes to MQTT itself.
        let mqtt_item = (on, label, settings.bridge.selected().is_none());

        let (icon_key, icon) = self.icon_for(ready, tray_value, settings, lang);
        let mut next = Shown {
            icon: icon_key,
            title: if cfg!(windows) { None } else { title },
            tooltip,
            lang: Some(lang),
            mqtt: Some(mqtt_item.clone()),
            lines: 0,
            status: status.is_some(),
            update: None,
        };
        let mut shown = i.shown.lock();
        next.update = shown.update.clone();
        let mut items = i.lines.lock();
        while items.len() < texts.len() {
            let id = format!("reading-{}", items.len());
            match MenuItem::with_id(i.tray.app_handle(), id, "", false, None::<&str>) {
                Ok(item) => items.push(item),
                Err(e) => {
                    warn!("tray menu update failed: {e}");
                    break;
                }
            }
        }
        next.lines = texts.len().min(items.len());
        for (item, text) in items.iter().zip(&texts) {
            let _ = item.set_text(text);
        }
        if shown.lines != next.lines || shown.status != next.status {
            for item in items.iter().take(shown.lines) {
                let _ = i.menu.remove(item);
            }
            if shown.status {
                let _ = i.menu.remove(&i.status);
            }
            // After "Open Dashboard" and its separator (and the update item
            // before them): the readings, then the status.
            let mut at = 2 + usize::from(shown.update.is_some());
            for item in items.iter().take(next.lines) {
                if let Err(e) = i.menu.insert(item, at) {
                    warn!("tray menu update failed: {e}");
                }
                at += 1;
            }
            if next.status
                && let Err(e) = i.menu.insert(&i.status, at)
            {
                warn!("tray menu update failed: {e}");
            }
        }
        if shown.lang != next.lang {
            let _ = i.open.set_text(tr.open_dashboard);
            let _ = i.open_at_login.set_text(tr.open_at_login);
            let _ = i.quit.set_text(tr.quit);
            if let Some(v) = &shown.update {
                let _ = i
                    .update
                    .set_text(fill(tr.update_available, &[("version", v)]));
            }
        }
        if shown.mqtt != next.mqtt {
            let _ = i.mqtt.set_checked(mqtt_item.0);
            let _ = i.mqtt.set_text(&mqtt_item.1);
            let _ = i.mqtt.set_enabled(mqtt_item.2);
        }
        if shown.icon != next.icon {
            let r = if cfg!(target_os = "macos") {
                i.tray.set_icon_templated(icon)
            } else {
                i.tray.set_icon(icon)
            };
            if let Err(e) = r {
                warn!("tray icon update failed: {e}");
            }
        }
        if shown.title != next.title {
            let _ = i.tray.set_title(next.title.as_deref());
        }
        if shown.tooltip != next.tooltip && !cfg!(target_os = "linux") {
            let _ = i.tray.set_tooltip(Some(&next.tooltip));
        }
        *shown = next;
    }

    #[cfg(target_os = "macos")]
    fn icon_for(
        &self,
        ready: bool,
        _value: Option<(Metric, f64)>,
        _settings: &Settings,
        _lang: Lang,
    ) -> (String, Option<Image<'static>>) {
        let bytes = if ready { icons::MAC_ON } else { icons::MAC_OFF };
        (format!("mac-{ready}"), image(bytes))
    }

    #[cfg(windows)]
    fn icon_for(
        &self,
        ready: bool,
        value: Option<(Metric, f64)>,
        settings: &Settings,
        lang: Lang,
    ) -> (String, Option<Image<'static>>) {
        let scale = self
            .inner
            .tray
            .app_handle()
            .primary_monitor()
            .ok()
            .flatten()
            .map_or(1.0, |m| m.scale_factor());
        let size = (16.0 * scale).round().clamp(16.0, 64.0) as u32;
        match (value, self.inner.renderer.as_ref()) {
            (Some((m, v)), Some(renderer)) => {
                let text = format::tile(m, v, settings.temperature_unit, settings.decimal(lang));
                let key = format!("tile-{text}-{size}");
                let rgba = renderer.render(&text, size, render::BRAND_RED);
                (key, Some(Image::new_owned(rgba, size, size)))
            }
            _ => (
                format!("static-{ready}-{size}"),
                image(icons::tile(size, ready)),
            ),
        }
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    fn icon_for(
        &self,
        ready: bool,
        _value: Option<(Metric, f64)>,
        _settings: &Settings,
        _lang: Lang,
    ) -> (String, Option<Image<'static>>) {
        (format!("static-{ready}"), image(icons::tile(32, ready)))
    }
}

/// A reading line of the menu: one sensor measuring one metric.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    metric: Metric,
    channel: u8,
    sensor_id: Option<String>,
}

/// A line for each sensor of each metric (a CO2 Module adds CO2), in the
/// order of `Metric::ALL`, then by channel, a channel's first sensor before
/// its further ones. None while there is no bridge: the status line says why.
fn reading_lines(device: &DeviceState, readings: &[Reading]) -> Vec<Line> {
    // The last readings outlive an unplugged bridge: no lines without one.
    if !device.is_ready() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for metric in Metric::ALL {
        let sources = device.sources().iter().filter(|s| s.metric == metric);
        let measured = readings.iter().filter(|r| r.values.get(metric).is_some());
        let mut lines: Vec<Line> = sources
            .map(|s| (s.channel, &s.sensor_id))
            .chain(measured.map(|r| (r.channel, &r.sensor_id)))
            .map(|(channel, sensor_id)| Line {
                metric,
                channel,
                sensor_id: sensor_id.clone(),
            })
            .collect();
        lines.sort_by(|a, b| (a.channel, &a.sensor_id).cmp(&(b.channel, &b.sensor_id)));
        lines.dedup();
        out.extend(lines);
    }
    out
}

/// The module behind a line, e.g. `Humidity Tag`.
fn module_name(line: &Line, sources: &[SensorSource]) -> Option<&'static str> {
    sources
        .iter()
        .find(|s| {
            s.metric == line.metric && s.channel == line.channel && s.sensor_id == line.sensor_id
        })
        .map(|s| s.module.name())
}

/// What tells a line from its metric's others: nothing for the first, the
/// module for the rest (`Humidity Tag`), numbered when another line of the
/// channel has the same name (`Temperature Tag 2`) and with the channel when
/// one of another channel has (`Climate Module R2, channel 1`). Never the I²C
/// address: too technical for the menu (the user, 2026-12-15).
fn line_name(lines: &[Line], line: &Line, sources: &[SensorSource], lang: Lang) -> Option<String> {
    let of_metric: Vec<&Line> = lines.iter().filter(|l| l.metric == line.metric).collect();
    if of_metric.first() == Some(&line) {
        return None;
    }
    let channel = fill(lang.tr().channel_n, &[("n", &line.channel.to_string())]);
    let Some(name) = module_name(line, sources) else {
        return Some(channel);
    };
    let twins: Vec<&Line> = of_metric
        .into_iter()
        .filter(|l| module_name(l, sources) == Some(name))
        .collect();
    let mut text = name.to_string();
    let on_channel: Vec<&Line> = twins
        .iter()
        .copied()
        .filter(|l| l.channel == line.channel)
        .collect();
    if on_channel.len() > 1 {
        let n = on_channel.iter().take_while(|l| **l != line).count() + 1;
        text = format!("{text} {n}");
    }
    if twins.iter().any(|l| l.channel != line.channel) {
        text = format!("{text}, {channel}");
    }
    Some(text)
}

/// The menu lines, one per sensor: "Temperature: 23.4 °C", then
/// "Temperature (Humidity Tag): 22.9 °C", with ⚠ while the sensor is beyond
/// a limit and "-" before its first value.
fn line_texts(
    lines: &[Line],
    readings: &[Reading],
    sources: &[SensorSource],
    alerts: &[ActiveAlert],
    unit: TemperatureUnit,
    lang: Lang,
    dec: format::Decimal,
) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            let metric = lang.tr().metric(line.metric);
            let label = match line_name(lines, line, sources, lang) {
                Some(name) => format!("{metric} ({name})"),
                None => metric.to_string(),
            };
            let value = readings
                .iter()
                .find(|r| r.channel == line.channel && r.sensor_id == line.sensor_id)
                .and_then(|r| r.values.get(line.metric));
            let Some(value) = value else {
                return format!("{label}: -");
            };
            let alerting = alerts.iter().any(|a| {
                a.metric == line.metric
                    && a.channel == line.channel
                    && a.sensor_id == line.sensor_id
            });
            let warn = if alerting { "  ⚠" } else { "" };
            let text = format::full(line.metric, value, unit, dec);
            format!("{label}: {text}{warn}")
        })
        .collect()
}

/// The values of `metric` from every sensor, in the order of the menu's
/// lines, for the tooltip: "23.4 °C / 22.9 °C". Windows cuts a tooltip at
/// 128 characters, so it names no sensors.
fn joined(
    metric: Metric,
    readings: &[Reading],
    unit: TemperatureUnit,
    dec: format::Decimal,
) -> Option<String> {
    let list: Vec<String> = readings
        .iter()
        .filter_map(|r| Some(format::full(metric, r.values.get(metric)?, unit, dec)))
        .collect();
    (!list.is_empty()).then(|| list.join(" / "))
}

/// The status line, when there is something to say: what is wrong, or the
/// time of the last reading once it is overdue (the readings above are old).
/// With fresh readings there is none (the user, 2026-10-18).
fn status_text(
    device: &DeviceState,
    reading: Option<&Reading>,
    settings: &Settings,
    lang: Lang,
    now_ms: i64,
) -> Option<String> {
    let tr = lang.tr();
    // Which one is read is a guess: more important than the time.
    if device.device().is_some_and(|d| d.bridges_connected > 1) {
        return Some(tr.several_bridges.into());
    }
    // Two intervals and a minute: a slow cycle or a CO2 measurement is no stall.
    let interval_ms = i64::try_from(settings.sample_interval_ms).unwrap_or(i64::MAX / 4);
    let overdue_ms = 2 * interval_ms + 60_000;
    Some(match device {
        DeviceState::Ready { .. } => match reading {
            None => tr.measuring.into(),
            Some(r) if now_ms - r.ts <= overdue_ms => return None,
            Some(r) => {
                let t = chrono::DateTime::from_timestamp_millis(r.ts)?;
                let time =
                    format::clock(t.with_timezone(&chrono::Local), settings.time_format, lang);
                fill(tr.updated, &[("time", &time)])
            }
        },
        DeviceState::Searching => tr.searching.into(),
        DeviceState::NoModule { .. } => tr.no_module.into(),
        DeviceState::Error { kind, .. } => match kind {
            DeviceErrorKind::NotFound => tr.not_connected,
            DeviceErrorKind::PermissionDenied => tr.no_permission,
            DeviceErrorKind::I2cDevNotLoaded => tr.i2c_dev_missing,
            DeviceErrorKind::Busy => tr.busy,
            DeviceErrorKind::Failed => tr.bridge_error,
            DeviceErrorKind::Unreachable => tr.remote_unreachable,
            DeviceErrorKind::Unauthorized => tr.remote_unauthorized,
            DeviceErrorKind::RemoteFailed => tr.remote_error,
            DeviceErrorKind::OwnAddress => tr.remote_own_address,
            DeviceErrorKind::UntrustedCertificate => tr.remote_untrusted,
            DeviceErrorKind::HttpsMismatch => tr.remote_error,
        }
        .into(),
    })
}

fn toggle_mqtt(app: &AppHandle) {
    let Some(state) = app.try_state::<crate::state::AppState>() else {
        return;
    };
    if let Err(e) = state.update_settings(|s| s.mqtt.enabled = !s.mqtt.enabled) {
        state.tray.set_mqtt_checked(state.settings().mqtt.enabled);
        let tr = crate::i18n::current(app).tr();
        let msg = crate::i18n::fill(tr.cannot_save_settings, &[("error", &e.to_string())]);
        crate::notify::send(app, "MQTT", &msg);
    }
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "update" => {
            if let Err(e) = crate::update::open_release(app) {
                warn!("cannot open the release page: {e}");
            }
        }
        "open" => crate::window::show_dashboard(app),
        "open_at_login" => crate::autostart::toggle(app),
        // Off the main thread: a settings save holding the settings lock
        // may be waiting for the main thread (to update this menu).
        "mqtt" => {
            let app = app.clone();
            std::thread::spawn(move || toggle_mqtt(&app));
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

fn on_tray_icon_event(tray: &TrayIcon, event: TrayIconEvent) {
    if cfg!(windows)
        && let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
    {
        crate::window::show_dashboard(tray.app_handle());
    }
}

#[cfg(test)]
mod tests {
    use tower_bridge_core::alerts::Bound;
    use tower_bridge_core::model::{Backend, DeviceInfo, ModuleKind, Values};

    use super::*;

    fn reading(channel: u8, temperature: Option<f64>) -> Reading {
        Reading {
            ts: 1_792_245_600_000,
            device: "SN".into(),
            channel,
            sensor_id: None,
            values: Values {
                temperature,
                ..Values::default()
            },
            altitude: None,
        }
    }

    /// A further sensor's reading.
    fn further(channel: u8, sensor_id: &str, temperature: f64) -> Reading {
        Reading {
            sensor_id: Some(sensor_id.into()),
            ..reading(channel, Some(temperature))
        }
    }

    fn source(channel: u8, module: ModuleKind, sensor_id: Option<&str>) -> SensorSource {
        SensorSource {
            metric: Metric::Temperature,
            channel,
            module,
            sensor: "X".into(),
            address: 0x40,
            sensor_id: sensor_id.map(str::to_string),
            address_collision: false,
        }
    }

    fn ready(sources: Vec<SensorSource>) -> DeviceState {
        DeviceState::Ready {
            device: DeviceInfo {
                backend: Backend::Hid,
                serial: "SN".into(),
                path: "p".into(),
                chip: None,
                bridges_connected: 1,
                modules: Vec::new(),
            },
            sources,
        }
    }

    fn alert(channel: u8, sensor_id: Option<&str>) -> ActiveAlert {
        ActiveAlert {
            metric: Metric::Temperature,
            channel,
            sensor_id: sensor_id.map(str::to_string),
            bound: Bound::High,
            since: 0,
            threshold: 25.0,
            value: 30.0,
        }
    }

    /// The menu's reading lines.
    fn menu(
        sources: Vec<SensorSource>,
        readings: &[Reading],
        alerts: &[ActiveAlert],
        lang: Lang,
    ) -> Vec<String> {
        let device = ready(sources);
        let lines = reading_lines(&device, readings);
        let c = TemperatureUnit::Celsius;
        line_texts(
            &lines,
            readings,
            device.sources(),
            alerts,
            c,
            lang,
            lang.into(),
        )
    }

    #[test]
    fn a_further_sensor_has_a_line_of_its_own() {
        let sources = vec![
            source(0, ModuleKind::ClimateModuleR2, None),
            source(0, ModuleKind::HumidityTag, Some("sht20-40")),
        ];
        let readings = [reading(0, Some(25.2)), further(0, "sht20-40", 25.4)];
        assert_eq!(
            menu(sources, &readings, &[], Lang::En),
            [
                "Temperature: 25.2 °C",
                "Temperature (Humidity Tag): 25.4 °C"
            ],
            "named by its module, never by its address"
        );
    }

    #[test]
    fn every_channel_has_a_line() {
        let sources = vec![
            source(0, ModuleKind::ClimateModuleR1, None),
            source(1, ModuleKind::TemperatureTag, None),
        ];
        let readings = [reading(0, Some(23.44)), reading(1, Some(19.5))];
        assert_eq!(
            menu(sources.clone(), &readings, &[], Lang::En),
            [
                "Temperature: 23.4 °C",
                "Temperature (Temperature Tag): 19.5 °C"
            ]
        );
        assert_eq!(
            menu(sources.clone(), &readings, &[], Lang::Cs),
            ["Teplota: 23,4 °C", "Teplota (Temperature Tag): 19,5 °C"]
        );
        // A sensor without a value yet keeps its line.
        let partial = [reading(0, None), reading(1, Some(19.5))];
        assert_eq!(
            menu(sources, &partial, &[], Lang::En),
            ["Temperature: -", "Temperature (Temperature Tag): 19.5 °C"]
        );
        // Values from a sensor the bridge does not list: its channel.
        assert_eq!(
            menu(Vec::new(), &readings, &[], Lang::En),
            ["Temperature: 23.4 °C", "Temperature (channel 1): 19.5 °C"]
        );
    }

    #[test]
    fn lines_of_the_same_name_are_told_apart() {
        let sources = vec![
            source(0, ModuleKind::TemperatureTag, None),
            source(0, ModuleKind::TemperatureTag, Some("tmp112-49")),
            source(0, ModuleKind::HumidityTag, Some("sht20-40")),
            source(1, ModuleKind::TemperatureTag, None),
        ];
        let readings = [
            reading(0, Some(21.0)),
            further(0, "sht20-40", 22.0),
            further(0, "tmp112-49", 23.0),
            reading(1, Some(24.0)),
        ];
        assert_eq!(
            menu(sources, &readings, &[], Lang::En),
            [
                "Temperature: 21.0 °C",
                "Temperature (Humidity Tag): 22.0 °C",
                "Temperature (Temperature Tag 2, channel 0): 23.0 °C",
                "Temperature (Temperature Tag, channel 1): 24.0 °C",
            ]
        );
    }

    #[test]
    fn the_warning_is_on_the_sensor_beyond_the_limit() {
        let sources = vec![
            source(0, ModuleKind::ClimateModuleR2, None),
            source(0, ModuleKind::HumidityTag, Some("sht20-40")),
        ];
        let readings = [reading(0, Some(23.0)), further(0, "sht20-40", 30.0)];
        let alerts = [alert(0, Some("sht20-40"))];
        assert_eq!(
            menu(sources.clone(), &readings, &alerts, Lang::En),
            [
                "Temperature: 23.0 °C",
                "Temperature (Humidity Tag): 30.0 °C  ⚠"
            ]
        );
        let elsewhere = [alert(1, None)];
        assert!(
            menu(sources, &readings, &elsewhere, Lang::En)
                .iter()
                .all(|l| !l.contains('⚠'))
        );
    }

    #[test]
    fn the_tooltip_lists_the_values_only() {
        let readings = [reading(0, Some(25.2)), further(0, "sht20-40", 25.4)];
        let c = TemperatureUnit::Celsius;
        assert_eq!(
            joined(Metric::Temperature, &readings, c, Lang::En.into()).as_deref(),
            Some("25.2 °C / 25.4 °C")
        );
        assert_eq!(
            joined(Metric::Humidity, &readings, c, Lang::En.into()),
            None
        );
    }

    #[test]
    fn status_lines() {
        let settings = Settings::default();
        let info = DeviceInfo {
            backend: Backend::Hid,
            serial: "SN".into(),
            path: "p".into(),
            chip: None,
            bridges_connected: 1,
            modules: Vec::new(),
        };
        let ready = DeviceState::Ready {
            device: info.clone(),
            sources: Vec::new(),
        };
        let r = reading(0, Some(1.0));
        let at = |offset_ms: i64| r.ts + offset_ms;
        assert_eq!(
            status_text(&ready, None, &settings, Lang::En, at(0)).as_deref(),
            Some(Lang::En.tr().measuring)
        );
        // Fresh readings: nothing to say. Overdue: the time of the last one.
        assert_eq!(
            status_text(&ready, Some(&r), &settings, Lang::En, at(5_000)),
            None
        );
        assert!(
            status_text(&ready, Some(&r), &settings, Lang::En, at(600_000))
                .is_some_and(|s| s.contains(':'))
        );
        assert_eq!(
            status_text(
                &DeviceState::NoModule {
                    device: info.clone()
                },
                None,
                &settings,
                Lang::En,
                at(0)
            )
            .as_deref(),
            Some("No sensors found")
        );
        let several = DeviceState::Ready {
            device: DeviceInfo {
                bridges_connected: 2,
                ..info
            },
            sources: Vec::new(),
        };
        assert_eq!(
            status_text(&several, Some(&r), &settings, Lang::En, at(5_000)).as_deref(),
            Some(Lang::En.tr().several_bridges),
            "the warning wins over the time"
        );
        let busy = DeviceState::Error {
            kind: DeviceErrorKind::Busy,
            message: String::new(),
        };
        assert_eq!(
            status_text(&busy, None, &settings, Lang::En, at(0)).as_deref(),
            Some(Lang::En.tr().busy)
        );
    }

    #[test]
    fn the_menu_lists_the_measured_metrics() {
        let co2 = SensorSource {
            metric: Metric::Co2,
            ..source(0, ModuleKind::Co2Module, None)
        };
        let device = ready(vec![co2, source(0, ModuleKind::Co2Module, None)]);
        let metrics = |device: &DeviceState| -> Vec<Metric> {
            reading_lines(device, &[reading(0, Some(21.0))])
                .into_iter()
                .map(|l| l.metric)
                .collect()
        };
        // CO2 before its first value still has its line, in the usual order.
        assert_eq!(metrics(&device), vec![Metric::Temperature, Metric::Co2]);
        assert!(metrics(&DeviceState::Searching).is_empty());
    }
}
