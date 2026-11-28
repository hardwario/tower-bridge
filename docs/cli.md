# tower-bridge-cli

`tower-bridge-cli` is the headless sibling of the TOWER Bridge desktop app. It
does everything the app does without a window:

- shows the values in a terminal dashboard;
- prints them for scripts, as text or JSON;
- switches the TOWER Relay Module, sets the outputs of the TOWER Sensor Module
  and writes the TOWER NFC Tag;
- exports the history;
- runs as a service on a computer without a desktop, such as a Raspberry Pi
  next to the bridge. The service records the history, checks the alert
  limits, publishes to MQTT and serves the REST API, Prometheus metrics and
  MCP.

It shares the app's data folder: the same settings, the same history.

## Install

Release archives (`tower-bridge-cli-<version>-<target>.tar.gz`, or `.zip` on
Windows) hold the binary, this file, the license and the third-party notices
(and on Linux the udev rule).

| Target | Systems |
|---|---|
| `x86_64-unknown-linux-gnu` | Linux on PCs (glibc 2.28 or newer) |
| `aarch64-unknown-linux-gnu` | 64-bit Raspberry Pi OS and other 64-bit ARM Linux |
| `universal-apple-darwin` | macOS 11 or newer, Apple silicon and Intel |
| `x86_64-pc-windows-msvc` | Windows 10 and 11 |

Put the binary somewhere on your `PATH`.

- **Linux:** install the udev rule so your user can open the bridge. For a
  service or an SSH session (no login at the computer itself), also join the
  `plugdev` group and log in again
  ([Linux notes](https://github.com/hardwario/tower-bridge/blob/main/docs/linux.md)):

  ```sh
  sudo cp 70-hardwario-tower-bridge.rules /etc/udev/rules.d/
  sudo udevadm control --reload && sudo udevadm trigger
  sudo usermod -aG plugdev $USER
  ```

- **macOS:** the binary is signed by HARDWARIO and notarized by Apple. A bare
  binary cannot carry its notarization ticket, so its first start checks with
  Apple online; offline, clear the quarantine flag once:
  `xattr -d com.apple.quarantine tower-bridge-cli`.

From source (Rust 1.99 or newer; on Linux also `libudev-dev`):

```sh
cargo install --locked --path crates/tower-bridge-cli
```

It needs a C compiler (SQLite, hidapi and the TLS library are compiled from
source) and, on Linux, `pkg-config` and `libudev-dev`.

## Everyday use

```sh
tower-bridge-cli                      # the dashboard (in a terminal)
tower-bridge-cli status               # the bridge, its modules and the latest values
tower-bridge-cli watch                # a line per reading; Ctrl+C stops
tower-bridge-cli --json watch | jq .  # the same as NDJSON
tower-bridge-cli relay                # the Relay Module's state
tower-bridge-cli relay true           # switch it to TRUE (or false)
tower-bridge-cli relay pulse --ms 3000  # TRUE or FALSE for 3 s, then back
tower-bridge-cli io                   # the Sensor Module: its outputs and input C
tower-bridge-cli io vdd true          # the supply on terminal VDD (R1.1 only), or false
tower-bridge-cli io a 56r             # the pull-up of terminal A (also b): off, 4k7 or 56r
tower-bridge-cli gps                  # position and fix
tower-bridge-cli nfc write hardwario.com/tower
tower-bridge-cli identify             # blink the LED on the bridge
tower-bridge-cli export --last 7d -o week.xlsx
tower-bridge-cli export --from 2026-10-01 --to 2026-10-08 > october.csv
tower-bridge-cli alerts               # limits, active alerts, recent alert log
tower-bridge-cli config set mqtt.host broker.local
tower-bridge-cli config get api.token # the REST and MCP token (secrets show only by their own key)
tower-bridge-cli config set api.token <token>  # your own token: at least 16 characters
```

`--help` after any command lists its options. `--simulate` uses a simulated
bridge with every module; its data is kept apart from the real data (in
`simulated/` inside the data folder).

### The dashboard

With the simulated bridge (`tower-bridge-cli --simulate`), 100 by 30 characters:

```text
 TOWER Bridge  ● connected over USB   interval 20 s   via this process
┌ Values ──────────────────────────────┐┌ Temperature (°C) · last hour ────────────────────────────┐
│I²C 0  CO2 Module, Climate Module R2  ││24.3  │┌─────┐                                            │
│       Humidity Tag, Temperature Tag  ││      ││I²C 0│⡠⠤⢄⣀⣄⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣠⡠⡠⠤⠤⠤│
│       VOC-LP Tag                     ││      ││I²C 1│                                            │
│▸Temperature      23.8 °C  ▁▅▃▄▅▆▅▅▇█ ││      │└─────┘                                            │
│   Temperature Tag     25.1 °C        ││      │                                                   │
│   Humidity Tag     25.1 °C           ││      │                                                   │
│ Humidity          38.6 %  ▇▃▆▅▃▂▁█▅▅ ││      │                                                   │
│   Humidity Tag      34.1 %           ││21.9  │                                                   │
│ Illuminance       632 lx  ▂▁▃▃▃▄▄▅▄█ ││      │                                                   │
│ Pressure      1005.1 hPa  ▅▁▇▁█▃▃▅▂▁ ││      │                                                   │
│ CO₂                    …             ││      │                                                   │
│ VOC                    …             ││      │            ⢀ ⢀⡀ ⣀ ⡀                               │
│I²C 1  Barometer Tag, Humidity Tag    ││      │⠈⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠁⠉⠁⠈⠉ ⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠒⠙⠉⠒⠓⠒⠚⠒⠒⠒⠒⠒│
│       Lux Meter Tag                  ││19.6  │                                                   │
│ Temperature      20.1 °C  ▆▄▃█▁▃▃▂▁▁ ││      └───────────────────────────────────────────────────│
│ Humidity          48.8 %  █▅▇▅▂▃▁▁▂▂ ││-60 min                      -30 min                   now│
└──────────────────────────────────────┘└──────────────────────────────────────────────────────────┘
┌ Relay ──────────────────┐┌ GPS ───────────────────┐┌ NFC ────────────────────┐┌ I/O ─────────────┐
│● TRUE                   ││50.77117, 15.05633      ││No URL                   ││VDD off  C off    │
│t TRUE  f FALSE  p pulse ││±2 m, 9 satellites      ││n write a URL            ││A off  B off      │
└─────────────────────────┘└────────────────────────┘└─────────────────────────┘└──────────────────┘
┌ Log ─────────────────────────────────────────────────────────────────────────────────────────────┐
│09:28:29  INFO bridge connected over USB                                                          │
│09:28:33  INFO GPS receiver on channel 1 ready                                                    │
│09:28:33  INFO TOWER GPS Module found on I2C channel 1                                            │
│09:28:34  INFO relay switched true                                                                │
└──────────────────────────────────────────────────────────────────────────────────────────────────┘
 ↑↓  value  1 2 3  span  t f p  relay  i  identify  r  rescan  n  NFC  q  quit
```

The keys are listed in the footer:

| Key | Action |
|---|---|
| ↑ ↓ (or k j) | Choose the value whose chart is shown |
| 1 2 3 | Chart of the last hour, 24 hours or 7 days |
| t f | Switch the relay to TRUE or FALSE |
| p | Pulse the relay (the opposite state, for the configured length) |
| i | Blink the LED on the bridge |
| r | Look for modules again |
| n | Write a URL to the NFC Tag (Enter writes, Esc cancels) |
| q, Esc, F10, Ctrl+C | Quit |

The I/O box appears, as the fourth box of the devices row, while a TOWER Sensor
Module is connected; without one the row has the Relay, GPS and NFC boxes only.
It shows the module's outputs and input C, and says `C no GPIO` where `status`,
`io` and `watch` say `unsupported` (see below). It is display only, with no
keys: set the outputs with `tower-bridge-cli io`. A dashboard that follows a
running app or `run` asks it once a second, so a short pulse on input C may not
show in the box.

The dashboard needs a terminal of at least 60 by 16 characters.

### The Sensor Module

`io` shows the TOWER Sensor Module and sets its outputs, on the simulated
bridge or a real one:

```text
$ tower-bridge-cli io
TOWER Sensor Module  R1.1
  Place              I²C channel 0, address 0x3E
  VDD                off
  A                  off
  B                  off
  C                  off
$ tower-bridge-cli io a 56r      # prints the state afterwards, the rest unchanged
$ tower-bridge-cli io vdd true
$ tower-bridge-cli io b 4k7
```

| Command | Effect |
|---|---|
| `io` | Show the state; `--json` prints the object of `GET /api/v1/io` ([api.md](https://github.com/hardwario/tower-bridge/blob/main/docs/api.md)) |
| `io vdd true` or `false` | Switch the supply on terminal VDD (R1.1 only) |
| `io a off`, `4k7` or `56r` | The pull-up of terminal A: none, 4.7 kΩ or 56 Ω; one replaces the other |
| `io b off`, `4k7` or `56r` | The same for terminal B |

A terminal never has both its resistors on at once. The outputs are static:
they stay as they are when the command, the app or `run` ends. Input C is
shown as `C high` or `C low` once it is read and its level has settled. Reading
is off by default, since the pin has no pull resistor and an open terminal
floats: turn it on with `config set io.read_input_c true` (or the switch on
the app's card) only when terminal C is wired and has a pull-up. Without a
level, `C` says why: `off` (the setting), `n/a` (an R1.0 has no terminal C),
`unsupported` (no direct USB HID access, which on Linux means the kernel's
`hid_ft260` driver holds the bridge, see
[linux.md](https://github.com/hardwario/tower-bridge/blob/main/docs/linux.md))
or `unknown` (read, but two equal reads have not settled it yet; a command run
right after the start may print it). Analog inputs, 1-Wire and reading A and B
are not available through the Bridge Module. `VDD` says `n/a` on an R1.0,
which cannot switch it.

Exit codes of `io`:

| Code | When |
|---|---|
| 2 | An invalid value (`io a 5k`, `io vdd maybe`) or a missing one |
| 4 | No Sensor Module: `error: no TOWER Sensor Module is connected`; also against a running app older than this version, which does not report one |
| 1 | `io vdd` on an R1.0, which has no switch: `error: the TOWER Sensor Module R1.0 cannot switch VDD`, with the hint `Sensor Module R1.0 has no VDD switch`; nothing is switched. Also a running instance that does not allow changes (the hint says to turn on Allow changes) |
| 3 | Busy, as for every command |

`status` has a row for it, `TOWER Sensor Module R1.1  channel 0  VDD off  A off  B 56 Ω  C high`.
`watch` prints a line when the module is found, when an output changes and when
input C changes (see JSON output). `run` logs when the module is found or gone
and when an output changes, for example `Sensor Module outputs: VDD on  A 4.7 kΩ  B off`.
A change of input C is logged at debug level only (`run -vv`), as `input C high`
or `input C low`: a terminal left open floats and can change many times a second,
which would fill a service's journal.

Following a running instance through its API, `watch` and the dashboard ask it
once a second. A change of input C that lasts less than that, a short press of
a button for example, is lost there. A `watch` that runs the service itself
(nothing else holds the bridge) is told of every change as it happens.

## One data folder, one instance

The app and the CLI keep their settings and history in one folder:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/com.hardwario.tower-bridge` |
| Windows | `%LOCALAPPDATA%\com.hardwario.tower-bridge`, or a `data` folder next to the running exe (the CLI shares a portable app's data only from the same folder) |
| Linux | `~/.local/share/com.hardwario.tower-bridge` |

`--data-dir` (or `TOWER_BRIDGE_DATA_DIR`) chooses another folder.
`tower-bridge-cli config path` shows the settings file.

Only one program can open the bridge. One instance per data folder runs the
service and holds the bridge: the desktop app, `tower-bridge-cli run`, or the
dashboard. The other commands work like this:

- **Nothing runs:** they open the bridge themselves for a moment. Nothing is
  recorded or published. An instance that starts meanwhile waits for the
  bridge and takes it over when the command ends.
- **An instance runs with its API server on:** they go through its API
  server. Changes such as switching the relay or setting the Sensor Module's
  outputs need **Allow changes**.
- **An instance runs without its API server:** they stop with exit code 3 and
  say what holds the bridge. Turn the API server on (in the app: Settings,
  API & MCP, Enable API server; for `run`: `config set api.enabled true`
  while it is stopped).

`export`, `alerts` and `config get` read the folder directly and work at any
time. `config set` refuses while an instance runs, because that instance
would overwrite the change.

## Running as a service

`tower-bridge-cli run` records the history, checks the alert limits, publishes
to MQTT and serves the API, as the settings say. It logs to stderr. It stops
on Ctrl+C, SIGTERM or SIGHUP: it saves the sensors' state, sends MQTT
`offline` and switches the LED off. Configure it before the first start, for
example:

```sh
tower-bridge-cli config set mqtt.enabled true
tower-bridge-cli config set mqtt.host broker.local
tower-bridge-cli config set api.enabled true          # the other commands, the dashboard, REST
tower-bridge-cli config set api.mcp true              # MCP for AI assistants
tower-bridge-cli config set api.allow_control true    # switching the relay, setting the Sensor Module's outputs, writing the NFC Tag
```

### systemd (Linux, Raspberry Pi)

A user service, which runs while you are logged in (or always, after
`loginctl enable-linger $USER`). Put this in
`~/.config/systemd/user/tower-bridge.service`:

```ini
[Unit]
Description=TOWER Bridge
After=network-online.target

[Service]
ExecStart=%h/.local/bin/tower-bridge-cli run
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
```

Then:

```sh
systemctl --user daemon-reload
systemctl --user enable --now tower-bridge
journalctl --user -u tower-bridge -f
```

### launchd (macOS)

Put this in `~/Library/LaunchAgents/com.hardwario.tower-bridge-cli.plist`,
with the path of your binary:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.hardwario.tower-bridge-cli</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/bin/tower-bridge-cli</string>
    <string>run</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>/tmp/tower-bridge-cli.log</string>
</dict>
</plist>
```

Then `launchctl load ~/Library/LaunchAgents/com.hardwario.tower-bridge-cli.plist`.

### Windows

Start `tower-bridge-cli.exe run` from a Task Scheduler task with the trigger
"At log on".

## MCP for AI assistants

`tower-bridge-cli mcp` is an MCP server over stdin and stdout. It forwards to
the running instance's API server, which needs `api.enabled` and `api.mcp`
(and `api.allow_control` for the tools that change things; see
[api.md](https://github.com/hardwario/tower-bridge/blob/main/docs/api.md)):

```json
{ "mcpServers": { "tower-bridge": { "command": "tower-bridge-cli", "args": ["mcp"] } } }
```

## JSON output

With `--json`:

- `status` prints `{"via": ..., "status": {"device", "latest", "relay", "nfc",
  "gps", "io", "active_alerts", "mqtt", "sample_interval_ms"}}` (`io` is `null`
  without a Sensor Module);
- `relay`, `io`, `gps` and `nfc` print their objects as in the REST API
  ([api.md](https://github.com/hardwario/tower-bridge/blob/main/docs/api.md));
- `status` lists, under a channel's values, each further sensor of a
  quantity the channel already has (a Humidity Tag next to a Climate Module)
  with its own values, and a `Warning` line for a suspected second device at
  one address; in JSON these are the readings with `"sensor"` in `latest` and
  `device.warnings`;
- `watch` prints one object per line. Readings have `"type": "reading"`
  (a further sensor's with `"sensor": "sht20-40"`; as text `I²C 0 · Humidity
  Tag sht20-40`);
  changes of the bridge, the relay, the Sensor Module, the NFC Tag and alerts
  have `"type": "device"`, `"relay"`, `"io"`, `"nfc"` and `"alert"`, and the
  GPS position `"type": "gps"` (every 5 s, or when it changes while following
  a running instance). An `io` line is `{"type": "io", "io": {...}}` with the
  object of `GET /api/v1/io` (`channel`, `address`, `revision`, `vdd`, `a`,
  `b`, `c`, `c_status`), or `"io": null` when the module is gone; it comes
  when the module is found, when an output changes and when input C settles
  on a new level or its status changes. As text it is a line on stderr, for
  example `Sensor Module: VDD off  A off  B off  C high`.

Values are in SI units, as in the REST API: °C, %, lx, Pa, ppm, ppb. Times are
Unix milliseconds.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Done |
| 1 | Error |
| 2 | Usage: an unknown command or option, an invalid value, or no terminal for the dashboard |
| 3 | Busy: another instance or program holds the bridge, or a setting cannot change while the service runs |
| 4 | Not found: no bridge, or not the module the command needs, or no history yet |
| 130 | Stopped with Ctrl+C before it was done; the bridge was released cleanly (`run`, `watch` and the dashboard end with 0, since Ctrl+C is how they end) |

Errors go to stderr as `error: ...`, often with a `hint: ...` line that says
the way out.

## Bringing up hardware

`tower-bridge-cli toolbox` holds the low-level tools from the bring-up of new
modules. They open the bridge directly, without the service:

| Tool | Does |
|---|---|
| `scan` | List the bridges the computer sees |
| `probe` | Find the sensors and print a measurement in the format of hardwario/enmon |
| `led on`, `led off` | Switch the bridge LED |
| `i2c-scan` | List the I²C addresses that answer, per channel |
| `i2c-identify` | Name the chips of the modules and tags on each channel |
| `i2c-read`, `i2c-write` | Raw transfers, e.g. `i2c-read 0x38 0x00 --len 2` |
| `co2`, `voc`, `gps` | Measure with one module directly |
| `nfc-scan` | Look for an NFC Tag at every address |

`--channel auto|0|1`, `--backend auto|hid|i2c-dev` and `--trace` (every FT260
report on stderr) go before the tool, e.g. `tower-bridge-cli toolbox --trace
probe`.
