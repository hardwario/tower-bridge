//! The dashboard drawn into a test terminal and read back as text, and its
//! keys driven directly.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tower_bridge_core::model::{
    Backend, DeviceInfo, DeviceState, Metric, ModuleKind, Reading, SensorSource, Values,
};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::sensor_module::{InputStatus, Pull, Revision, SensorModuleInfo};
use tower_bridge_service::MqttState;
use tower_bridge_service::settings::TemperatureUnit;

use super::app::{Action, App, Span};
use super::ui;
use crate::access::Snapshot;

fn source(metric: Metric, channel: u8, module: ModuleKind) -> SensorSource {
    SensorSource {
        metric,
        channel,
        module,
        sensor: "SHT30".into(),
        address: 0x45,
        id: "sht30-45".into(),
        primary: true,
    }
}

fn snapshot() -> Snapshot {
    let now = tower_bridge_core::acquisition::unix_ms();
    Snapshot {
        device: DeviceState::Ready {
            device: DeviceInfo {
                backend: Backend::Hid,
                serial: "ft260".into(),
                path: "sim".into(),
                chip: None,
                bridges_connected: 1,
            },
            sources: vec![
                source(Metric::Temperature, 0, ModuleKind::ClimateModuleR2),
                source(Metric::Humidity, 0, ModuleKind::ClimateModuleR2),
                source(Metric::Temperature, 1, ModuleKind::TemperatureTag),
            ],
            warnings: Vec::new(),
        },
        latest: vec![
            Reading {
                ts: now,
                device: "ft260".into(),
                channel: 0,
                sensor: None,
                values: Values {
                    temperature: Some(23.44),
                    humidity: Some(41.2),
                    ..Values::default()
                },
                altitude: None,
            },
            Reading {
                ts: now,
                device: "ft260".into(),
                channel: 1,
                sensor: None,
                values: Values {
                    temperature: Some(19.9),
                    ..Values::default()
                },
                altitude: None,
            },
        ],
        relay: Some(RelayInfo {
            channel: 0,
            address: 0x3B,
            state: Some(true),
            pulse_until: None,
        }),
        nfc: Some(NfcInfo {
            channel: 0,
            address: 0x08,
            part: "NT3H2111".into(),
            url: Some("https://www.hardwario.com".into()),
            formatted: true,
        }),
        gps: None,
        io: None,
        active_alerts: Vec::new(),
        mqtt: Some(MqttState::Connected {
            address: "broker:1883".into(),
        }),
        sample_interval_ms: 20_000,
        unit: TemperatureUnit::Celsius,
    }
}

fn render(app: &App, w: u16, h: u16) -> String {
    // The test backend cannot fail.
    let Ok(mut terminal) = Terminal::new(TestBackend::new(w, h));
    let _ =
        terminal.draw(|f| ui::draw(f, app, &["12:00:00  INFO bridge connected over USB".into()]));
    let buf = terminal.backend().buffer().clone();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn shows_values_devices_and_keys() {
    let mut app = App::new("this terminal".into(), TemperatureUnit::Celsius);
    app.set_snapshot(snapshot());
    for (w, h) in [(80, 24), (120, 40)] {
        let screen = render(&app, w, h);
        for text in [
            "TOWER Bridge",
            "connected over USB",
            "broker:1883",
            "I²C 0",
            "Climate Module R2",
            "Temperature",
            "23.4 °C",
            "41.2 %",
            "19.9 °C",
            "● TRUE",
            "hardwario.com",
            "MQTT ● broker:1883",
            "bridge connected over USB",
            "quit",
        ] {
            assert!(screen.contains(text), "{w}x{h} lacks {text:?}:\n{screen}");
        }
    }
}

/// An R1.1 with VDD on, a 4.7 kΩ pull-up on A, 56 Ω on B and input C high.
fn sensor_module() -> SensorModuleInfo {
    SensorModuleInfo {
        channel: 0,
        address: 0x3E,
        revision: Revision::R1_1,
        vdd: Some(true),
        a: Pull::PullUp4k7,
        b: Pull::PullUp56r,
        c: Some(true),
        c_status: InputStatus::Ok,
    }
}

#[test]
fn the_devices_row_shows_the_sensor_module() {
    let mut app = App::new("this terminal".into(), TemperatureUnit::Celsius);
    let show = |app: &mut App, io: Option<SensorModuleInfo>| {
        let mut snap = snapshot();
        snap.io = io;
        app.set_snapshot(snap);
    };
    // Without a Sensor Module there is no I/O box, and the other three keep
    // the row, so that at 80 columns the NFC box still shows its URL.
    show(&mut app, None);
    for (w, h) in [(80, 24), (120, 40)] {
        let screen = render(&app, w, h);
        assert!(!screen.contains("I/O"), "{w}x{h} has a box:\n{screen}");
        assert!(screen.contains("hardwario.com"), "{w}x{h}:\n{screen}");
        assert_eq!(
            screen.matches("Not connected").count(),
            1,
            "{w}x{h}: only the GPS:\n{screen}"
        );
    }
    // With one the box shows the outputs and input C in the short name's
    // dashboard style, next to the boxes that were there before.
    show(&mut app, Some(sensor_module()));
    for (w, h) in [(80, 24), (120, 40)] {
        let screen = render(&app, w, h);
        for text in [
            "I/O",
            "VDD on",
            "C high",
            "A 4.7 kΩ",
            "B 56 Ω",
            "Relay",
            "● TRUE",
            "NFC",
            "GPS",
        ] {
            assert!(screen.contains(text), "{w}x{h} lacks {text:?}:\n{screen}");
        }
        assert_eq!(screen.matches("Not connected").count(), 1, "only the GPS");
    }
    // What the input says when it has no level, and what an R1.0 lacks.
    let with = |change: fn(&mut SensorModuleInfo)| {
        let mut m = sensor_module();
        change(&mut m);
        m
    };
    for (io, expect) in [
        (with(|m| m.c = Some(false)), "C low"),
        (with(|m| m.c = None), "C unknown"),
        (
            with(|m| {
                m.c = None;
                m.c_status = InputStatus::Disabled;
            }),
            "C off",
        ),
        (
            with(|m| {
                m.vdd = None;
                m.c = None;
                m.revision = Revision::R1_0;
                m.c_status = InputStatus::NotAvailable;
            }),
            "VDD n/a",
        ),
    ] {
        show(&mut app, Some(io));
        let screen = render(&app, 100, 30);
        assert!(screen.contains(expect), "lacks {expect:?}:\n{screen}");
    }
    // A bridge that gives no GPIO access: "C no GPIO" in the box, so the
    // longest line, "VDD off  C no GPIO", fills its 18 columns instead of
    // being cut ("unsupported" would be). The other commands keep the word.
    let mut m = sensor_module();
    m.vdd = Some(false);
    m.c = None;
    m.c_status = InputStatus::Unsupported;
    show(&mut app, Some(m));
    for (w, h) in [(80, 24), (120, 40)] {
        let screen = render(&app, w, h);
        assert!(
            screen.contains("│VDD off  C no GPIO│"),
            "{w}x{h}:\n{screen}"
        );
        assert!(!screen.contains("unsupported"), "{w}x{h}:\n{screen}");
    }
}

#[test]
fn a_small_terminal_asks_for_room() {
    let app = App::new("this terminal".into(), TemperatureUnit::Celsius);
    assert!(render(&app, 50, 12).contains("Make the terminal at least"));
}

#[test]
fn keys() {
    let mut app = App::new("x".into(), TemperatureUnit::Celsius);
    assert_eq!(
        app.handle_key(key(KeyCode::Char('t'))),
        Action::None,
        "no relay yet"
    );
    app.set_snapshot(snapshot());
    assert_eq!(app.handle_key(key(KeyCode::Char('t'))), Action::Relay(true));
    assert_eq!(
        app.handle_key(key(KeyCode::Char('f'))),
        Action::Relay(false)
    );
    assert_eq!(app.handle_key(key(KeyCode::Char('p'))), Action::Pulse);
    let mut release = key(KeyCode::Char('q'));
    release.kind = KeyEventKind::Release;
    assert_eq!(
        app.handle_key(release),
        Action::None,
        "releases are ignored"
    );

    assert_eq!(app.selected_metric(), Some(Metric::Temperature));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.selected_metric(), Some(Metric::Humidity));
    for _ in 0..5 {
        app.handle_key(key(KeyCode::Down));
    }
    assert_eq!(app.selected, 2, "stops at the last row");
    assert_eq!(app.handle_key(key(KeyCode::Char('2'))), Action::Span);
    assert_eq!(app.span, Span::Day);
    assert_eq!(
        app.handle_key(key(KeyCode::Char('2'))),
        Action::None,
        "already"
    );

    // Typing a URL takes every key, q included.
    assert_eq!(app.handle_key(key(KeyCode::Char('n'))), Action::None);
    for c in "q.io".chars() {
        assert_eq!(app.handle_key(key(KeyCode::Char(c))), Action::None);
    }
    assert_eq!(
        app.handle_key(key(KeyCode::Enter)),
        Action::WriteNfc("q.io".into())
    );
    assert_eq!(app.input, None);

    app.busy = true;
    assert_eq!(
        app.handle_key(key(KeyCode::Char('i'))),
        Action::None,
        "one action at a time"
    );
    assert_eq!(app.handle_key(key(KeyCode::Char('q'))), Action::Quit);
    assert_eq!(
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        Action::Quit
    );
}

/// An hour of history every 2 minutes on both channels, with a gap of
/// 20 minutes on channel 0.
fn history() -> tower_bridge_core::store::History {
    use tower_bridge_core::store::{History, Series};
    let now = tower_bridge_core::acquisition::unix_ms();
    let t: Vec<f64> = (0..30)
        .map(|i| (now - 3_600_000 + i * 120_000) as f64 / 1000.0)
        .collect();
    let series = |base: f64, gap: bool| Series {
        avg: (0..30)
            .map(|i| (!(gap && (10..20).contains(&i))).then_some(base + f64::from(i % 7)))
            .collect(),
        min: vec![None; 30],
        max: vec![None; 30],
    };
    History {
        from: now - 3_600_000,
        to: now,
        bucket_ms: 120_000,
        t,
        channels: vec![0, 1],
        temperature: vec![series(20.0, true), series(15.0, false)],
        humidity: vec![series(40.0, false), Series::default()],
        ..History::default()
    }
}

#[test]
fn the_chart_breaks_at_gaps_and_sparklines_show() {
    let mut app = App::new("this terminal".into(), TemperatureUnit::Celsius);
    app.set_snapshot(snapshot());
    app.history = Some(history());
    let now = tower_bridge_core::acquisition::unix_ms() as f64 / 1000.0;
    let lines = ui::segments(&app, Metric::Temperature, now - 3600.0);
    let runs: Vec<usize> = lines.iter().map(|(_, runs)| runs.len()).collect();
    assert_eq!(runs, vec![2, 1], "channel 0 has a gap, channel 1 none");
    let screen = render(&app, 100, 30);
    assert!(screen.contains("Temperature (°C) · last hour"), "{screen}");
    assert!(screen.contains("-60 min") && screen.contains("now"));
    assert!(
        screen
            .chars()
            .any(|c| ('\u{2801}'..='\u{28FF}').contains(&c)),
        "braille lines"
    );
    assert!(screen.contains('▁') || screen.contains('█'), "sparklines");
}

#[test]
fn a_small_terminal_keeps_the_keys_and_a_false_relay_shows() {
    let mut app = App::new("this terminal".into(), TemperatureUnit::Celsius);
    let mut snap = snapshot();
    if let Some(r) = &mut snap.relay {
        r.state = Some(false);
    }
    app.set_snapshot(snap);
    let screen = render(&app, 60, 16);
    assert!(screen.contains("quit"), "{screen}");
    assert!(screen.contains("● FALSE"));
}

#[test]
fn the_url_input_edits_and_cancels() {
    let mut app = App::new("x".into(), TemperatureUnit::Celsius);
    app.set_snapshot(snapshot());
    app.handle_key(key(KeyCode::Char('n')));
    for c in "abc".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(app.input.as_deref(), Some("ab"));
    assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::None);
    assert_eq!(app.input, None, "cancelled");
    assert_eq!(
        app.handle_key(key(KeyCode::Esc)),
        Action::Quit,
        "Esc quits outside the input"
    );
}
