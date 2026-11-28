//! `watch`: readings as they come, as text lines or NDJSON, with the
//! changes of the bridge, the relay, the Sensor Module, the NFC Tag, the GPS
//! position and the alerts.

use std::collections::HashMap;
use std::io::Write;
use std::time::Duration;

use anyhow::Result;
use crossbeam_channel::{Receiver, select, tick};
use serde_json::{Value, json};
use tower_bridge_core::alerts::{ActiveAlert, AlertEvent, AlertKind};
use tower_bridge_core::gps::GpsInfo;
use tower_bridge_core::model::{DeviceState, Metric, Reading};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::sensor_module::SensorModuleInfo;
use tower_bridge_service::Mode;
use tower_bridge_service::settings::TemperatureUnit;

use super::Out;
use crate::access::{Access, Ctx, Event, Snapshot, device_failure, events};
use crate::output;

pub fn watch(ctx: &Ctx, out: Out, count: Option<u32>) -> Result<()> {
    let stop = crate::stop::receiver();
    let (observer, rx) = events();
    let access = Access::open(ctx, Mode::Session, observer)?;
    let unit = ctx.settings()?.temperature_unit;
    let mut printer = Printer {
        out,
        unit,
        sources: Vec::new(),
        count,
        printed: 0,
        gps_fix: None,
    };
    let result = match &access {
        Access::Local(_) => follow(&mut printer, &rx, &stop),
        Access::Remote(_) => {
            eprintln!("Following {}.", access.describe());
            poll(&access, &mut printer, &stop)
        }
    };
    access.close();
    // The reader went away (`watch | head`): done, the bridge released.
    match result {
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe) =>
        {
            Ok(())
        }
        other => other,
    }
}

/// Prints what `watch` reports.
struct Printer {
    out: Out,
    unit: TemperatureUnit,
    /// The sources last reported, to name further sensors.
    sources: Vec<tower_bridge_core::model::SensorSource>,
    count: Option<u32>,
    printed: u32,
    /// The last GPS fix printed as text (the position comes every 5 s).
    gps_fix: Option<Option<bool>>,
}

impl Printer {
    /// One reading; `true` once `--count` readings are out.
    fn reading(&mut self, r: &Reading) -> Result<bool> {
        let mut stdout = std::io::stdout().lock();
        if self.out.json {
            let mut v = serde_json::to_value(r)?;
            if let Value::Object(map) = &mut v {
                map.insert("type".into(), json!("reading"));
            }
            writeln!(stdout, "{v}")?;
        } else {
            let place = match &r.sensor {
                None => format!("I²C {}", r.channel),
                Some(id) => {
                    let module = self
                        .sources
                        .iter()
                        .find(|s| s.channel == r.channel && s.id == *id)
                        .map_or("sensor", |s| s.module.name());
                    format!("I²C {} · {module} {id}", r.channel)
                }
            };
            let mut text = format!("{}  {}", output::time(r.ts), self.out.style.dim(&place));
            for metric in Metric::ALL {
                if let Some(v) = r.values.get(metric) {
                    text += &format!(
                        "  {} {}",
                        output::metric_name(metric),
                        output::value(metric, Some(v), self.unit)
                    );
                }
            }
            writeln!(stdout, "{text}")?;
        }
        stdout.flush()?;
        self.printed += 1;
        Ok(self.count.is_some_and(|n| self.printed >= n))
    }

    /// A change of state: a JSON line on stdout, or a message on stderr.
    fn meta(&self, kind: &str, mut value: Value, text: &str) -> Result<()> {
        if self.out.json {
            if let Value::Object(map) = &mut value {
                map.insert("type".into(), json!(kind));
            }
            let mut stdout = std::io::stdout().lock();
            writeln!(stdout, "{value}")?;
            stdout.flush()?;
        } else if !text.is_empty() {
            eprintln!("{text}");
        }
        Ok(())
    }

    fn device(&mut self, d: &DeviceState) -> Result<()> {
        self.sources = d.sources().to_vec();
        self.meta(
            "device",
            json!({ "device": d }),
            &format!("bridge: {}", output::device(d)),
        )
    }

    fn relay(&self, r: Option<&RelayInfo>) -> Result<()> {
        self.meta(
            "relay",
            json!({ "relay": r }),
            &format!(
                "relay: {}",
                r.map_or("not connected", |r| output::relay_state(r.state))
            ),
        )
    }

    fn io(&self, io: Option<&SensorModuleInfo>) -> Result<()> {
        self.meta("io", json!({ "io": io }), &io_text(io))
    }

    fn nfc(&self, n: Option<&NfcInfo>) -> Result<()> {
        self.meta(
            "nfc",
            json!({ "nfc": n }),
            &format!(
                "NFC Tag: {}",
                n.map_or("not connected", |n| n.url.as_deref().unwrap_or("no URL"))
            ),
        )
    }

    fn gps(&mut self, g: Option<&GpsInfo>) -> Result<()> {
        if self.out.json {
            return self.meta("gps", json!({ "gps": g }), "");
        }
        // As text, only a change of fix is news.
        let fix = g.map(|g| g.fix);
        if self.gps_fix != Some(fix) {
            self.gps_fix = Some(fix);
            eprintln!(
                "GPS: {}",
                g.map_or("not connected".into(), super::status::gps_summary)
            );
        }
        Ok(())
    }

    fn alert(&self, a: &AlertEvent) -> Result<()> {
        let text = output::alert(a, self.unit, &self.sources);
        let text = match a.kind {
            AlertKind::Triggered => format!("alert: {text}"),
            AlertKind::Recovered => format!("alert over: {text}"),
        };
        self.meta("alert", json!({ "alert": a }), &text)
    }
}

/// The `watch` line for the Sensor Module. It goes to stderr, where every
/// line is plain (`Style` is for stdout), so it never carries colour codes.
fn io_text(io: Option<&SensorModuleInfo>) -> String {
    let plain = output::Style { color: false };
    format!(
        "Sensor Module: {}",
        io.map_or("not connected".into(), |io| output::io_state(plain, io))
    )
}

/// Print the reports of the service running here until stopped.
fn follow(p: &mut Printer, rx: &Receiver<Event>, stop: &Receiver<()>) -> Result<()> {
    // Searching comes first; the next state says whether there is a bridge.
    let mut found = false;
    loop {
        select! {
            recv(stop) -> _ => return Ok(()),
            recv(rx) -> ev => {
                let Ok(ev) = ev else { return Ok(()) };
                match ev {
                    Event::Reading(r) => {
                        if p.reading(&r)? {
                            return Ok(());
                        }
                    }
                    Event::Device(d) => {
                        if !found && !matches!(d, DeviceState::Searching) {
                            found = true;
                            if let Some(f) = device_failure(&d) {
                                return Err(f);
                            }
                        }
                        p.device(&d)?;
                    }
                    Event::Relay(r) => p.relay(r.as_ref())?,
                    Event::Io(io) => p.io(io.as_ref())?,
                    Event::Nfc(n) => p.nfc(n.as_ref())?,
                    Event::Gps(g) => p.gps(g.as_ref())?,
                    Event::Alert(a) => p.alert(&a)?,
                    Event::Mqtt(_) | Event::Refresh => {}
                }
            }
        }
    }
}

/// An alert event from a change of the active alerts.
fn alert_event(a: &ActiveAlert, kind: AlertKind, ts: i64, value: f64) -> AlertEvent {
    AlertEvent {
        ts,
        metric: a.metric,
        channel: a.channel,
        sensor: a.sensor.clone(),
        bound: a.bound,
        kind,
        value,
        threshold: a.threshold,
        notify: true,
    }
}

/// Follow a running instance by asking for its state every second; report
/// what changed.
fn poll(access: &Access, p: &mut Printer, stop: &Receiver<()>) -> Result<()> {
    let ticker = tick(Duration::from_secs(1));
    let mut seen: HashMap<(u8, Option<String>), i64> = HashMap::new();
    // The starting state, as the service here would report it; readings
    // already there are not new.
    let mut last: Snapshot = access.snapshot()?;
    p.device(&last.device)?;
    p.relay(last.relay.as_ref())?;
    p.io(last.io.as_ref())?;
    p.nfc(last.nfc.as_ref())?;
    p.gps(last.gps.as_ref())?;
    for r in &last.latest {
        seen.insert((r.channel, r.sensor.clone()), r.ts);
    }
    loop {
        select! {
            recv(stop) -> _ => return Ok(()),
            recv(ticker) -> _ => {
                let now = access.snapshot()?;
                if now.device != last.device {
                    p.device(&now.device)?;
                }
                if now.relay != last.relay {
                    p.relay(now.relay.as_ref())?;
                }
                if now.io != last.io {
                    p.io(now.io.as_ref())?;
                }
                if now.nfc != last.nfc {
                    p.nfc(now.nfc.as_ref())?;
                }
                if now.gps != last.gps {
                    p.gps(now.gps.as_ref())?;
                }
                let key = |a: &ActiveAlert| (a.metric, a.channel, a.sensor.clone(), a.bound);
                for a in &now.active_alerts {
                    if !last.active_alerts.iter().any(|b| key(b) == key(a)) {
                        p.alert(&alert_event(a, AlertKind::Triggered, a.since, a.value))?;
                    }
                }
                for a in &last.active_alerts {
                    if !now.active_alerts.iter().any(|b| key(b) == key(a)) {
                        let value = now
                            .latest
                            .iter()
                            .find(|r| r.channel == a.channel && r.sensor == a.sensor)
                            .and_then(|r| r.values.get(a.metric))
                            .unwrap_or(a.value);
                        let ts = tower_bridge_core::acquisition::unix_ms();
                        p.alert(&alert_event(a, AlertKind::Recovered, ts, value))?;
                    }
                }
                for r in &now.latest {
                    let series = (r.channel, r.sensor.clone());
                    if seen.get(&series).is_some_and(|ts| *ts >= r.ts) {
                        continue;
                    }
                    seen.insert(series, r.ts);
                    if p.reading(r)? {
                        return Ok(());
                    }
                }
                last = now;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tower_bridge_core::sensor_module::{InputStatus, Pull, Revision};

    use super::*;

    #[test]
    fn the_io_line_on_stderr_has_no_colour_codes() {
        // Input C without a level is the part `io_state` dims in colour.
        let io = SensorModuleInfo {
            channel: 0,
            address: 0x3E,
            revision: Revision::R1_1,
            vdd: Some(false),
            a: Pull::Off,
            b: Pull::PullUp56r,
            c: None,
            c_status: InputStatus::Disabled,
        };
        assert_eq!(
            io_text(Some(&io)),
            "Sensor Module: VDD off  A off  B 56 Ω  C off"
        );
        assert_eq!(io_text(None), "Sensor Module: not connected");
    }
}
