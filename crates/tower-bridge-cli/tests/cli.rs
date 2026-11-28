//! The command line's contract, without hardware: help, usage errors and
//! exit codes, and the commands against the simulated bridge in a data folder
//! of their own.

use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use assert_cmd::Command;
use predicates::prelude::*;

/// The CLI with its own data folder, untouched by the developer's shell.
fn cli(data: &tempfile::TempDir) -> Command {
    let mut cmd = Command::cargo_bin("tower-bridge-cli").unwrap_or_else(|e| panic!("{e}"));
    cmd.env_remove("TOWER_BRIDGE_DATA_DIR")
        .env_remove("TOWER_BRIDGE_SIMULATE")
        .env_remove("RUST_LOG")
        .env("NO_COLOR", "1")
        .arg("--data-dir")
        .arg(data.path());
    cmd
}

fn data() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn help_lists_the_commands() {
    let d = data();
    let help = cli(&d).arg("--help").assert().success();
    let out = String::from_utf8_lossy(&help.get_output().stdout).to_string();
    for word in [
        "[COMMAND]",
        "dashboard",
        "run",
        "status",
        "watch",
        "relay",
        "gps",
        "nfc",
        "identify",
        "rescan",
        "export",
        "alerts",
        "config",
        "mcp",
        "toolbox",
        "Exit codes",
    ] {
        assert!(out.contains(word), "help lacks {word:?}");
    }
    // "io" is a part of other words, so the command is found by its text.
    assert!(
        out.contains("Show the Sensor Module, or set its outputs"),
        "help lacks the io command:\n{out}"
    );
    cli(&d)
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn usage_errors_exit_2() {
    let d = data();
    cli(&d).arg("frobnicate").assert().code(2);
    cli(&d)
        .args(["relay", "pulse", "--ms", "10"])
        .assert()
        .code(2);
    cli(&d)
        .args(["export", "--last", "7d", "--from", "2026-10-01"])
        .assert()
        .code(2);
    cli(&d)
        .args(["--color", "rainbow", "status"])
        .assert()
        .code(2);
    // No terminal here: no dashboard.
    cli(&d)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("needs a terminal"));
    cli(&d).arg("dashboard").assert().code(2);
    cli(&d)
        .args(["nfc", "write", &"x".repeat(300)])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("240"));
}

#[test]
fn status_relay_and_nfc_on_the_simulated_bridge() {
    let d = data();
    cli(&d)
        .args(["--simulate", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("TOWER Climate Module R2"))
        .stdout(predicate::str::contains("Temperature"))
        // GitHub issue #2: the tags next to the Climate Module are measured.
        .stdout(predicate::str::contains("TOWER Humidity Tag"))
        .stdout(predicate::str::contains("SHT20 0x40 (sht20-40)"));
    let json = cli(&d)
        .args(["--simulate", "--json", "status"])
        .assert()
        .success();
    let v: serde_json::Value =
        serde_json::from_slice(&json.get_output().stdout).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["status"]["device"]["status"], "ready");
    assert_eq!(v["via"], "this process");
    let latest = v["status"]["latest"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let channels: Vec<&serde_json::Value> = latest
        .iter()
        .filter(|r| r.get("sensor").is_none())
        .collect();
    assert_eq!(channels.len(), 2, "a reading per channel: {latest:?}");
    let mut further: Vec<&str> = latest
        .iter()
        .filter(|r| r["channel"] == 0)
        .filter_map(|r| r["sensor"].as_str())
        .collect();
    further.sort_unstable();
    assert_eq!(
        further,
        ["sht20-40", "tmp112-48"],
        "and one per further sensor"
    );

    cli(&d)
        .args(["--simulate", "relay", "true"])
        .assert()
        .success()
        .stdout(predicate::str::contains("TRUE"));
    cli(&d)
        .args(["--simulate", "nfc", "write", "hardwario.com"])
        .assert()
        .success()
        .stdout(predicate::str::contains("https://hardwario.com"));
    cli(&d).args(["--simulate", "identify"]).assert().success();
}

/// The value of a labelled line of the detail output ("  VDD   off").
fn row(out: &str, label: &str) -> String {
    out.lines()
        .find_map(|l| l.trim_start().strip_prefix(label).map(str::trim))
        .filter(|rest| !rest.is_empty())
        .unwrap_or_else(|| panic!("no {label:?} row in:\n{out}"))
        .to_string()
}

fn json(out: &assert_cmd::assert::Assert) -> serde_json::Value {
    serde_json::from_slice(&out.get_output().stdout).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn io_on_the_simulated_bridge() {
    let d = data();
    // The simulated Sensor Module is an R1.1 on channel 0, everything off;
    // input C is not read unless the setting says so.
    let shown = cli(&d).args(["--simulate", "io"]).assert().success();
    let text = String::from_utf8_lossy(&shown.get_output().stdout).to_string();
    assert!(
        text.starts_with("TOWER Sensor Module"),
        "the full product name: {text}"
    );
    assert_eq!(row(&text, "TOWER Sensor Module"), "R1.1");
    assert_eq!(row(&text, "Place"), "I²C channel 0, address 0x3E");
    assert_eq!(row(&text, "VDD"), "off");
    assert_eq!(row(&text, "A"), "off");
    assert_eq!(row(&text, "B"), "off");
    assert_eq!(row(&text, "C"), "off");

    // `--json` is the API's JSON, with the same snake_case fields.
    let v = json(
        &cli(&d)
            .args(["--simulate", "--json", "io"])
            .assert()
            .success(),
    );
    assert_eq!(v["channel"], 0);
    assert_eq!(v["address"], 62);
    assert_eq!(v["revision"], "r1_1");
    assert_eq!(v["vdd"], false);
    assert_eq!(v["a"], "off");
    assert_eq!(v["b"], "off");
    assert!(v["c"].is_null());
    assert_eq!(v["c_status"], "disabled");

    // A change answers with the new state. Every call is a process with a
    // fresh simulated bridge, so this checks the answer, and that setting one
    // terminal switches nothing else on; not that changes persist.
    let a = cli(&d)
        .args(["--simulate", "io", "a", "4k7"])
        .assert()
        .success();
    let text = String::from_utf8_lossy(&a.get_output().stdout).to_string();
    assert_eq!(row(&text, "A"), "4.7 kΩ");
    assert_eq!(row(&text, "B"), "off");
    let b = cli(&d)
        .args(["--simulate", "--json", "io", "b", "56r"])
        .assert()
        .success();
    let v = json(&b);
    assert_eq!(v["b"], "56r");
    assert_eq!(v["a"], "off");
    let vdd = cli(&d)
        .args(["--simulate", "io", "vdd", "true"])
        .assert()
        .success();
    let text = String::from_utf8_lossy(&vdd.get_output().stdout).to_string();
    assert_eq!(row(&text, "VDD"), "on");
    let v = json(
        &cli(&d)
            .args(["--simulate", "--json", "io", "vdd", "false"])
            .assert()
            .success(),
    );
    assert_eq!(v["vdd"], false);

    // Values clap does not know are usage errors, before any bridge opens.
    cli(&d)
        .args(["--simulate", "io", "a", "5k"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("4k7"));
    cli(&d)
        .args(["--simulate", "io", "vdd", "maybe"])
        .assert()
        .code(2);
    cli(&d).args(["--simulate", "io", "b"]).assert().code(2);

    // `status` lists the module next to the relay.
    cli(&d)
        .args(["--simulate", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "TOWER Sensor Module R1.1  channel 0  VDD off  A off  B off  C off",
        ));
    let v = json(
        &cli(&d)
            .args(["--simulate", "--json", "status"])
            .assert()
            .success(),
    );
    assert_eq!(v["status"]["io"]["revision"], "r1_1");
    assert_eq!(v["status"]["io"]["a"], "off");
}

#[test]
fn watch_prints_ndjson() {
    let d = data();
    let out = cli(&d)
        .args(["--simulate", "--json", "watch", "--count", "2"])
        .timeout(Duration::from_secs(60))
        .assert()
        .success();
    let lines: Vec<serde_json::Value> = String::from_utf8_lossy(&out.get_output().stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let readings: Vec<&serde_json::Value> =
        lines.iter().filter(|v| v["type"] == "reading").collect();
    assert_eq!(readings.len(), 2);
    assert!(readings[0]["temperature"].is_number());
    // The Sensor Module is reported when it is found, like the relay.
    let io: Vec<&serde_json::Value> = lines.iter().filter(|v| v["type"] == "io").collect();
    assert!(!io.is_empty(), "no io line in {lines:?}");
    assert_eq!(io[0]["io"]["revision"], "r1_1");
    assert_eq!(io[0]["io"]["b"], "off");
}

#[test]
fn config_reads_and_checks_values() {
    let d = data();
    cli(&d)
        .args(["config", "set", "sample_interval_ms", "30000"])
        .assert()
        .success();
    cli(&d)
        .args(["config", "get", "sample_interval_ms"])
        .assert()
        .success()
        .stdout("30000\n");
    cli(&d)
        .args(["config", "set", "mqtt.host", "broker.local"])
        .assert()
        .success();
    cli(&d)
        .args(["config", "get", "mqtt.host"])
        .assert()
        .success()
        .stdout("broker.local\n");
    cli(&d)
        .args(["config", "set", "mqtt.nope", "1"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("mqtt.host"));
    cli(&d)
        .args(["config", "set", "sample_interval_ms", "soon"])
        .assert()
        .code(2);
    // The token is a secret.
    cli(&d)
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"(set)\""));
}

#[test]
fn export_without_history_is_not_found() {
    let d = data();
    cli(&d).arg("export").assert().code(4);
    cli(&d).args(["export", "--last", "soon"]).assert().code(2);
}

/// Stops the background service when the test ends, also on failure.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_running_service_holds_the_bridge() {
    let d = data();
    let bin = assert_cmd::cargo::cargo_bin("tower-bridge-cli");
    let child = Process::new(&bin)
        .env_remove("TOWER_BRIDGE_DATA_DIR")
        .arg("--data-dir")
        .arg(d.path())
        .args(["--simulate", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("{e}"));
    let _running = Running(child);
    // A command started before the service took its lock would open the
    // bridge itself: wait for the lock.
    let lock = d.path().join("simulated").join("tower-bridge.lock");
    let deadline = Instant::now() + Duration::from_secs(20);
    while tower_bridge_service::lock::InstanceLock::holder(&lock).is_none() {
        assert!(Instant::now() < deadline, "the service never started");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Its API server is off by default: commands cannot reach it.
    cli(&d)
        .args(["--simulate", "status"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("API server"));
    cli(&d).args(["--simulate", "run"]).assert().code(3);
    cli(&d)
        .args(["--simulate", "config", "set", "mqtt.port", "1884"])
        .assert()
        .code(3);
}

#[test]
fn the_simulation_variable_takes_1_as_the_app_does() {
    let d = data();
    cli(&d)
        .env("TOWER_BRIDGE_SIMULATE", "1")
        .args(["--json", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"ready\""));
    cli(&d).args(["watch", "--count", "0"]).assert().code(2);
}

#[test]
fn config_keeps_text_text_and_refuses_damaged_files() {
    let d = data();
    // Digits stay a password, and it is not echoed.
    cli(&d)
        .args(["config", "set", "mqtt.password", "123456"])
        .assert()
        .success()
        .stdout(predicate::str::contains("123456").not());
    cli(&d)
        .args(["config", "get", "mqtt.password"])
        .assert()
        .success()
        .stdout("123456\n");
    cli(&d)
        .args(["config", "set", "mqtt", "{}"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("mqtt.host"));
    // A file with an error is not overwritten with defaults.
    let file = d.path().join("settings.json");
    std::fs::write(&file, "{ \"mqtt\": { \"host\": \"x\", } }").unwrap_or_else(|e| panic!("{e}"));
    cli(&d)
        .args(["config", "set", "mqtt.host", "y"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("problems"));
    assert!(
        std::fs::read_to_string(&file)
            .unwrap_or_default()
            .contains("\"x\", }"),
        "untouched"
    );
}

#[test]
fn config_takes_negative_numbers_null_and_masks_every_secret() {
    let d = data();
    cli(&d)
        .args(["config", "set", "alerts.temperature.min", "-10"])
        .assert()
        .success()
        .stdout(predicate::str::contains("-10"));
    cli(&d)
        .args(["config", "set", "tray_metric", "null"])
        .assert()
        .success();
    cli(&d)
        .args(["config", "get", "tray_metric"])
        .assert()
        .success()
        .stdout("null\n");
    cli(&d)
        .args(["config", "set", "mqtt.password", "(my-secret"])
        .assert()
        .success();
    cli(&d)
        .args(["--json", "config", "show"])
        .assert()
        .success()
        .stdout(predicate::str::contains("my-secret").not());
    cli(&d)
        .args(["config", "get", "mqtt"])
        .assert()
        .success()
        .stdout(predicate::str::contains("my-secret").not());
    cli(&d)
        .args(["config", "get", "mqtt.password"])
        .assert()
        .success()
        .stdout("(my-secret\n");
    // Too short for a token: refused, not swapped for a random one.
    cli(&d)
        .args(["config", "set", "api.token", "mytoken"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("16 characters"));
    cli(&d)
        .args(["config", "set", "api.token", "a-token-of-twenty-chars"])
        .assert()
        .success();
    cli(&d)
        .args(["config", "get", "api.token"])
        .assert()
        .success()
        .stdout("a-token-of-twenty-chars\n");
    cli(&d)
        .args(["--simulate", "toolbox", "scan"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Simulated"));
}
