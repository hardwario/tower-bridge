# tower-bridge-cli

`tower-bridge-cli` is the headless sibling of the TOWER Bridge desktop app. It
does everything the app does without a window:

- shows the values in a terminal dashboard;
- prints them for scripts, as text or JSON;
- switches the TOWER Relay Module and writes the TOWER NFC Tag;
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
| `armv7-unknown-linux-gnueabihf` | 32-bit Raspberry Pi OS on a Raspberry Pi 2 or newer, and other ARMv7 hard-float Linux |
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

### Raspberry Pi OS: Debian package

On Raspberry Pi OS, install the Debian package from the release instead of
the archive: `tower-bridge-cli_<version>-1_arm64.deb` for 64-bit,
`tower-bridge-cli_<version>-1_armhf.deb` for 32-bit (a Raspberry Pi 2 or
newer, not a Pi 1, Zero or Zero W).

```sh
sudo apt install ./tower-bridge-cli_<version>-1_arm64.deb
```

It installs the binary, the udev rule and a system service `tower-bridge`,
which starts at once and at every boot. The service runs
`tower-bridge-cli run` as the user `tower-bridge`, with its data in
`/var/lib/tower-bridge`; nobody needs to be logged in.

```sh
systemctl status tower-bridge
journalctl -u tower-bridge -f
```

The data folder belongs to that user, so run other commands as that user with
that folder. As yourself, with your own data folder, a command would not see
the service and would use the bridge at the same time, which mixes up both
programs' I²C transfers. Change the settings while the service is stopped,
since `config set` refuses while it runs:

```sh
sudo systemctl stop tower-bridge
sudo -u tower-bridge tower-bridge-cli --data-dir /var/lib/tower-bridge config set api.enabled true
sudo systemctl start tower-bridge
sudo -u tower-bridge tower-bridge-cli --data-dir /var/lib/tower-bridge status
```

To follow this Raspberry Pi from the desktop app (a remote bridge), also set
`api.allow_lan true`, and `api.allow_control true` for changes, the same way.
Read the token with
`sudo -u tower-bridge tower-bridge-cli --data-dir /var/lib/tower-bridge config get api.token`:
without `sudo -u tower-bridge` and `--data-dir` the command reads your own data
folder and prints another token.

`sudo apt remove tower-bridge-cli` stops the service and keeps the data and
the user, and prints where the data stayed. `sudo apt purge tower-bridge-cli` also deletes
`/var/lib/tower-bridge`, with the whole history and the settings, and the
user.

### From source

Rust 1.99 or newer and Node.js 26 or newer, which builds the dashboard for
phones; on Linux also `libudev-dev`:

```sh
npm ci && npm run build:dashboard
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
tower-bridge-cli gps                  # position and fix
tower-bridge-cli nfc write hardwario.com/tower
tower-bridge-cli nfc write-dashboard  # the phone dashboard's link; only through the running app or run, with network access and Allow changes
tower-bridge-cli nfc write-dashboard --metrics temperature,humidity  # the same, showing only these values
tower-bridge-cli nfc write-dashboard --no-token  # a link without the read-only token; needs api.public_dashboard
tower-bridge-cli identify             # blink the LED on the bridge
tower-bridge-cli export --last 7d -o week.xlsx
tower-bridge-cli export --from 2026-10-01 --to 2026-10-08 > october.csv
tower-bridge-cli alerts               # limits, active alerts, recent alert log
tower-bridge-cli config set mqtt.host broker.local
tower-bridge-cli config get api.token # the REST and MCP token (secrets, also mqtt.password, show
                                      # only by their own key; the tokens in bridge.remotes never)
tower-bridge-cli config set api.token <token>  # your own token: at least 16 characters
tower-bridge-cli config get api.read_token     # the token that only reads events, readings and alerts
tower-bridge-cli config set api.read_token <token>  # the same rules; config set needs the service stopped
```

`--help` after any command lists its options. `--simulate` uses a simulated
bridge with every module; its data is kept apart from the real data (in
`simulated/` inside the data folder).

### The dashboard

With the simulated bridge (`tower-bridge-cli --simulate`), 100 by 30 characters:

```text
 TOWER Bridge  ● connected over USB   interval 20 s   via this process
┌ Values ──────────────────────────────┐┌ Temperature (°C) · last hour ────────────────────────────┐
│I²C 0  CO2 Module, Climate Module R2  ││23.4  │┌─────┐                                            │
│       VOC-LP Tag                     ││      ││I²C 0│⠤⢄⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⣀⢄⣀⡠⢤⣀⣀⣀⣀⣀⣀⡀⡀         │
│▸Temperature      22.7 °C  █▆▅▆▅▂▃▁▃▃ ││      ││I²C 1│                                 ⠈⠈⠉⠉⠉⠉⠉⠋⠑⠒⠒│
│ Humidity          46.9 %  ▁▄▂▁█▇▆▅▃▂ ││      │└─────┘                                            │
│ Illuminance        23 lx  ▆▃▄▄▁▄█▄▇▂ ││      │                                                   │
│ Pressure       999.3 hPa  ▄▂▂▃▁▅▂▅█▅ ││      │                                                   │
│ CO₂              563 ppm  ▄          ││      │                                                   │
│ VOC               43 ppb  ▁█         ││21.1  │                                                   │
│I²C 1  Barometer Tag, Humidity Tag    ││      │                                                   │
│       Lux Meter Tag, VOC Tag         ││      │                                                   │
│ Temperature      19.4 °C  █▄▂▃▃▁▁▄▃▃ ││      │                                                   │
│ Humidity          55.1 %  ▃▁▃▄▃▇▇█▇▆ ││      │                                                   │
│ Illuminance        44 lx  ▆█▃▃▃▄▁▅▄▄ ││      │⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠒⠑⠒⠒⠒⠒⠑⠑⠑⠒⠒⠒⠊⠑⠉⠙⠊⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉│
│ Pressure       999.4 hPa  ▄▁▅▅▆▄█▆▇▂ ││18.8  │                                                   │
│ VOC               31 ppb  ▇█▁        ││      └───────────────────────────────────────────────────│
│ eCO₂             400 ppm  ▄▄▄        ││-60 min                      -30 min                   now│
└──────────────────────────────────────┘└──────────────────────────────────────────────────────────┘
┌ Relay ────────────────────────┐┌ GPS ───────────────────────────┐┌ NFC ──────────────────────────┐
│● TRUE                         ││50.77117, 15.05632              ││No URL                         │
│t TRUE  f FALSE  p pulse       ││±2 m, 9 satellites              ││n write a URL                  │
└───────────────────────────────┘└────────────────────────────────┘└───────────────────────────────┘
┌ Log ─────────────────────────────────────────────────────────────────────────────────────────────┐
│18:12:31  INFO bridge connected over USB                                                          │
│18:12:35  INFO GPS receiver on channel 1 ready                                                    │
│18:12:35  INFO TOWER GPS Module found on I2C channel 1                                            │
│18:12:36  INFO relay switched true                                                                │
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

The dashboard needs a terminal of at least 60 by 16 characters.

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
  server. Changes such as switching the relay need **Allow changes**. The
  token goes only to the port the instance writes to `api-port.txt` in the
  data folder while its server listens, never to another program on the
  configured port.
- **An instance runs without its API server:** they stop with exit code 3 and
  say what holds the bridge. Turn the API server on (in the app: Settings,
  API & MCP, Enable API server; for `run`: `config set api.enabled true`
  while it is stopped). A TOWER Bridge older than 1.2.0 writes no
  `api-port.txt` and counts as running without its API server.

`export`, `alerts` and `config get` read the folder directly and work at any
time. `config set` refuses while an instance runs, because that instance
would overwrite the change.

## Running as a service

`tower-bridge-cli run` records the history, checks the alert limits, publishes
to MQTT and serves the API, as the settings say. It logs to stderr. It stops
on Ctrl+C, SIGTERM or SIGHUP: it switches a running relay pulse back, saves
the sensors' state, sends MQTT `offline` and switches the LED off. It goes on
when the program that reads its log ends (`run 2>&1 | tee log`). Configure it before the first start, for
example:

```sh
tower-bridge-cli config set mqtt.enabled true
tower-bridge-cli config set mqtt.host broker.local
tower-bridge-cli config set api.enabled true          # the other commands, the dashboard, REST
tower-bridge-cli config set api.mcp true              # MCP for AI assistants
tower-bridge-cli config set api.allow_control true    # switching the relay, writing the NFC Tag
tower-bridge-cli config set api.allow_lan true        # other computers, with the token
tower-bridge-cli config set api.tls true              # only HTTPS from them
tower-bridge-cli config set api.announce false        # no mDNS announcement with api.allow_lan
```

With `api.tls`, `run` logs the certificate's SHA-256 fingerprint when the API
server starts, and `status` prints it too, so it can be compared with what the
other computer shows ([api.md](https://github.com/hardwario/tower-bridge/blob/main/docs/api.md#https)).

### systemd (Linux, Raspberry Pi)

The Debian package brings a system service of its own (see
[Raspberry Pi OS: Debian package](#raspberry-pi-os-debian-package)); do not
run this user service next to it, since both would use the bridge at once and mix up their I²C
transfers. The packaged service runs restricted by systemd and writes only to
`/var/lib/tower-bridge`.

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
  "gps", "active_alerts", "mqtt", "sample_interval_ms"}}`;
- `relay`, `gps` and `nfc` print their objects as in the REST API
  ([api.md](https://github.com/hardwario/tower-bridge/blob/main/docs/api.md));
- `status` lists, under a channel's values, each further sensor of a
  quantity the channel already measures (a Humidity Tag next to a Climate
  Module) with its own values; in JSON these are the readings with a
  `"sensor_id"` in `latest`;
- `status` prints a `Warning` line under a channel whose sensor looks like two
  devices at one I²C address, with the channel to move the tag to; in JSON
  that source in `device.sources` has `"address_collision": true`;
- `watch` prints one object per line. Readings have `"type": "reading"`
  (a further sensor's with `"sensor_id": "sht20-40"`; as text `I²C 0 · TOWER
  Humidity Tag sht20-40`);
  changes of the bridge, the relay, the NFC Tag and alerts have `"type":
  "device"`, `"relay"`, `"nfc"` and `"alert"`, and the GPS position
  `"type": "gps"` (every 5 s, or when it changes while following a running
  instance).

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
