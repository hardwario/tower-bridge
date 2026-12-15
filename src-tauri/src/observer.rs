//! The service's events for the desktop: webview events for the dashboard,
//! the tray, and native notifications.

use std::sync::OnceLock;

use tauri::{AppHandle, Emitter, Manager};
use tower_bridge_core::alerts::{ActiveAlert, AlertEvent, AlertKind, Bound};
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{DeviceState, Reading, source_label};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_service::{ApiState, MqttState, Observer, ServiceState, Settings};

use crate::format::{self, SettingsExt};
use crate::i18n::{Lang, fill};
use crate::notify;
use crate::tray::TrayController;

pub struct AppObserver {
    app: AppHandle,
    /// Built once the service started (and took the data folder's lock).
    tray: OnceLock<TrayController>,
}

impl AppObserver {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            tray: OnceLock::new(),
        }
    }

    pub fn set_tray(&self, tray: TrayController) {
        let _ = self.tray.set(tray);
    }
}

fn titled(state: &ServiceState, title: &str) -> String {
    let settings = state.settings();
    match settings.bridge.selected() {
        Some(r) if state.is_remote(&settings) => format!("{} · {title}", r.name),
        _ => title.to_string(),
    }
}

impl Observer for AppObserver {
    fn refresh(&self, state: &ServiceState) {
        let Some(tray) = self.tray.get() else {
            return;
        };
        let settings = state.shown_settings();
        let device = state.device.read().clone();
        let latest = state.latest.read().clone();
        let alerts = state.alerts.read().clone();
        let mqtt = state.mqtt.read().clone();
        tray.update(&device, &latest, &settings, &alerts, &mqtt);
    }

    fn reading(&self, _: &ServiceState, reading: &Reading) {
        let _ = self.app.emit("reading", reading);
    }

    fn device(&self, _: &ServiceState, device: &DeviceState) {
        let _ = self.app.emit("device-state", device);
    }

    fn relay(&self, _: &ServiceState, relay: Option<&RelayInfo>) {
        let _ = self.app.emit("relay-state", relay);
    }

    fn nfc(&self, _: &ServiceState, nfc: Option<&NfcInfo>) {
        let _ = self.app.emit("nfc-state", nfc);
    }

    fn gps(&self, _: &ServiceState, gps: Option<&GpsInfo>) {
        let _ = self.app.emit("gps-state", gps);
    }

    fn alert(&self, state: &ServiceState, ev: &AlertEvent) {
        let _ = self.app.emit("alert", ev);
        if !ev.notify {
            return;
        }
        let settings = state.settings();
        let unit = settings.temperature_unit;
        let lang = Lang::effective(settings.language);
        let tr = lang.tr();
        let dec = settings.decimal(lang);
        let value = format::full(ev.metric, ev.value, unit, dec);
        let limit = format::full(ev.metric, ev.threshold, unit, dec);
        let vars = [("value", value.as_str()), ("limit", limit.as_str())];
        let (title, body) = match (ev.kind, ev.bound) {
            (AlertKind::Triggered, Bound::High) => {
                (tr.high(ev.metric).to_string(), fill(tr.above_limit, &vars))
            }
            (AlertKind::Triggered, Bound::Low) => {
                (tr.low(ev.metric).to_string(), fill(tr.below_limit, &vars))
            }
            (AlertKind::Recovered, _) => (
                fill(tr.back_to_normal, &[("metric", tr.metric(ev.metric))]),
                fill(tr.within_limits, &vars),
            ),
        };
        // With the metric measured by several sensors, say which one.
        let device = state.device.read().clone();
        let title = match source_label(
            device.sources(),
            ev.metric,
            ev.channel,
            ev.sensor_id.as_deref(),
            tr.channel_n,
        ) {
            Some(source) => format!("{title} · {source}"),
            None => title,
        };
        notify::send(&self.app, &titled(state, &title), &body);
    }

    fn alerts_active(&self, _: &ServiceState, active: &[ActiveAlert]) {
        let _ = self.app.emit("alerts-active", active);
    }

    fn mqtt(&self, _: &ServiceState, mqtt: &MqttState) {
        let _ = self.app.emit("mqtt-state", mqtt);
    }

    fn api(&self, _: &ServiceState, api: &ApiState) {
        let _ = self.app.emit("api-state", api);
    }

    fn bridge_lost(&self, state: &ServiceState) {
        let tr = Lang::effective(state.settings().language).tr();
        let body = if state.remote().is_some() {
            tr.remote_lost
        } else {
            tr.lost_body
        };
        notify::send(&self.app, &titled(state, tr.lost_title), body);
    }

    fn bridge_back(&self, state: &ServiceState) {
        let tr = Lang::effective(state.settings().language).tr();
        notify::send(
            &self.app,
            &titled(state, tr.reconnected_title),
            tr.reconnected_body,
        );
    }

    fn settings_changed(&self, state: &ServiceState, old: &Settings, new: &Settings) {
        if old.theme != new.theme {
            crate::window::apply_theme(&self.app, new.theme);
        }
        if old.check_for_updates != new.check_for_updates
            && let Some(updates) = self.app.try_state::<crate::update::Updates>()
        {
            updates.set_enabled(&self.app, new.check_for_updates);
        }
        let _ = self.app.emit("settings-changed", &*state.shown_settings());
    }
}
