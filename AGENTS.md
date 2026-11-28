# AGENTS.md

Working notes for everyone who changes this repository, people and coding agents alike. This file covers:

- the architecture,
- the commands,
- the conventions,
- the rules for working safely next to real hardware,
- what earlier sessions learned the hard way.

Keep it current. If a change makes a statement here wrong, fix the statement in the same change. If you learn something non-obvious, add it to [Key learnings](#key-learnings).

Open and ongoing work is tracked in [TODO.md](TODO.md); released changes go in [CHANGELOG.md](CHANGELOG.md).

## What this is

TOWER Bridge is a tray-first desktop app (Tauri 2, Rust, Svelte 5) for the HARDWARIO TOWER Bridge Module, an FTDI FT260 USB-HID to I²C bridge. It:

- reads the TOWER Climate Module, the TOWER sensor tags (temperature, humidity, illuminance, pressure), the TOWER CO2 Module and the VOC-LP Tag on both I²C channels of the bridge;
- switches the TOWER Relay Module, sets the outputs of the TOWER Sensor Module and reads its input C, shows the TOWER GPS Module's position on an offline map, and writes a URL to the TOWER NFC Tag;
- stores the history in SQLite;
- shows charts and alerts;
- offers MQTT, REST, Prometheus metrics and MCP.

It continues the CLI tool hardwario/enmon. MIT license, © HARDWARIO a.s.

## Commands

Prerequisites: Rust 1.99+, Node 22+. On Linux, see the CI workflow for the apt packages.

```sh
npm ci                                       # once
npm run dev                                  # browser preview, open http://localhost:1420/preview.html
npm run tauri dev                            # the real app with hot reload
TOWER_BRIDGE_SIMULATE=1 npm run tauri dev    # no hardware needed: a simulated bridge with every module
                                             # (Climate Module, tags, relay, CO2, VOC-LP, GPS, NFC, Sensor Module)
cargo run -p tower-bridge-cli -- --simulate  # the terminal dashboard on the simulated bridge
cargo run -p tower-bridge-cli -- --help      # status, watch, relay, io, gps, nfc, export, config, run, toolbox, ...
```

A debug binary that embeds the built frontend and needs no dev server:

```sh
npm run build && cargo build -p tower-bridge --features tauri/custom-protocol
./target/debug/tower-bridge --simulate
```

Run all of these before handing work over; CI runs the same:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
npm run check
npm test
npm run test:ui          # every view and device state in the browser preview, in Chrome
npm run test:ui:webkit   # the same in WebKit, which macOS and Linux render the app with
                         # (once: npx playwright-core install webkit)
npm run build
```

After a visible UI change, regenerate the manual's screenshots with `npm run manual:screenshots`. It needs Google Chrome and takes about a minute; `-- alerts` (shot names) redoes only some shots.

After a visible change to the CLI dashboard, regenerate the README's screenshot of it with `npm run cli:screenshot`. It needs Python 3 and Google Chrome and takes about two minutes, since the simulated CO2 Module reports only after a minute. `docs/cli.md` shows the same screen as text (100 by 30): refresh it too, from the rows of an xterm.js buffer fed with the dashboard's output from the script's pseudo-terminal. The README's product photos (`docs/images/hardware/`) come from the docs site's repository, hardwario/website-hardwario-docs.

After adding, removing or updating a dependency (Cargo or npm), regenerate the third-party notices with `npm run notices`; CI runs `npm run notices -- --check`. Check new versions for advisories with `cargo audit` and `npm audit` (the Audit workflow runs both on lockfile changes and once a week; ignored advisories and why are in `.cargo/audit.toml`).

### The browser preview

`preview.html` runs the whole UI in a browser with a mocked backend (`src/preview.ts`). Query parameters select the situation, for example `?tab=manual&lang=de&theme=dark&relay=unknown`, or `tags=0` for a Climate Module alone. The full list is at the top of `src/preview.ts`. `scripts/ui-smoke.mjs` (`npm run test:ui`) walks through it and fails on errors; add a case there for every new view or state.

Use it with headless Chrome or Playwright to check layouts in every language and theme before touching the real app. `scripts/manual-screenshots.mjs` is a worked example.

## Architecture

```
crates/tower-bridge-core/   hardware, data and protocols; no Tauri dependency
  bus/                      I2cBus trait: FT260 over hidapi (I²C, the LED, header pin P7 as GPIOE), Linux i2c-dev (no GPIO), mock (also the simulated bridge with every module and a button on the Sensor Module's input C)
  sensors/                  SHT30, SHT20, TMP112, OPT3001, MPL3115A2, SGPC3, LP8 frames, SC16IS740 UART, CRC, identify (I²C part detection)
  climate.rs                I²C switch, sensor detection per channel and part, measurement cycles
  relay.rs                  Relay Module (TCA9534A/TCA9534 driving a latching relay)
  sensor_module.rs          Sensor Module (TCA9534A at 0x3E): revision test, outputs VDD, A and B, input C by polling
  nfc.rs                    NFC Tag (NTAG I²C plus): NDEF URI read and write
  co2.rs                    CO2 Module: LP8 power cycle, capacitor, state kept between measurements and runs
  gps.rs                    GPS Module: UBX configuration, NAV-PVT polling
  acquisition.rs            the thread that owns the device: reconnects, measures, runs commands
  alerts.rs                 pure alert engine (limits, hysteresis, repeat interval)
  store/                    SQLite schema, bucketed history, retention, CSV and XLSX export
  mqtt.rs                   client of the user's broker (rumqttc), publishing, relay and Sensor Module commands
  api/                      REST, OpenAPI, MCP (HTTP and stdio), security
crates/tower-bridge-service/ the service the app and the CLI share; no Tauri dependency
  service.rs                start and stop: instance lock, settings, store, acquisition, hub, API (Mode::Full or Session)
  hub.rs                    fans out acquisition events to the store, alerts, MQTT and the Observer
  observer.rs               what the service reports to its front end (app: webview, tray, notifications)
  control.rs                actions shared by the front ends, REST, MCP and MQTT; settings changes
  state.rs, api.rs          shared state; the API server and its backend; the MCP stdio bridge
  settings.rs, paths.rs     settings.json with versioned migrations; the data folder
  lock.rs                   one running instance per data folder (tower-bridge.lock)
crates/tower-bridge-cli/    tower-bridge-cli: the headless sibling (docs/cli.md)
  access.rs, remote.rs      reach the bridge: the service here, or a running instance through its API
  cmd/                      the commands; toolbox.rs holds the bring-up tools
  tui/                      the terminal dashboard (ratatui): app.rs state and keys, ui.rs drawing, tests.rs
  build.rs                  the Windows exe's version resource (publisher, product, version)
src-tauri/                  the desktop app (package "tower-bridge")
  lib.rs                    startup, plugins, single instance, flags
  observer.rs               the service's events as webview events, tray updates and notifications
  state.rs                  AppState: the Service plus the tray, dereferencing to the service state
  commands.rs               Tauri commands for the webview
  tray/, window.rs          tray menu and icon, the dashboard window
  update.rs                 update notices: asks GitHub daily for the newest release
  i18n.rs                   tray and notification texts
src/                        Svelte 5 frontend, no router
  App.svelte                shell: sidebar navigation, tabs
  views/                    Overview (the Dashboard), Data (table and export), Alerts, Settings, Manual
  lib/live.svelte.ts        app state and backend events
  lib/chart-group.svelte.ts shared zoom and pan of the charts on a page
  lib/i18n/                 UI texts in en, cs, sk, de, pl
  lib/manual.ts             renders docs/manual for the Manual tab
  lib/map.ts                offline map of the GPS card: TopoJSON decoding, Web Mercator, canvas drawing
  assets/map/world.json     the map data (Natural Earth 1:10m), built by scripts/build-map.mjs
docs/                       cli.md, api.md, mqtt.md, hardware.md, linux.md, release.md, manual/
```

### Data flow

```
FT260 ─USB HID─> bus ─> acquisition thread ──AcqEvent──> hub thread ─┬─> ServiceState (latest values)
                          ▲                                          ├─> SQLite writer
                          │ AcqCommand                               ├─> alert engine
                          │                                          ├─> MQTT publisher
  front ends / REST / MCP / MQTT ─> control.rs                       └─> Observer: app (webview events,
                                                                         tray, notifications) or CLI
                                                                         (dashboard, log lines)
```

- **Several bridges.** Only the first bridge found is opened. The acquisition thread counts the plugged-in bridges (`Bridges::count`, on its own thread, since it owns the HID access) when one opens, every minute and on Rescan, and reports `DeviceInfo.bridges_connected`; the card and the tray warn above one.
- **One instance per data folder.** The desktop app, `tower-bridge-cli run` and the CLI dashboard each run the service (`tower-bridge-service`) and take the data folder's lock (`tower-bridge.lock`, an OS file lock that dies with the process). Short CLI commands run a `Mode::Session` (nothing recorded, published or served, settings only read) and take no lock, so the app starting at login next to a script waits for the bridge instead of refusing. When the lock is held, CLI commands go through the holder's API server, or stop with exit code 3 when it is off; `config set` always refuses then, since the holder would overwrite the file.
- **Front ends through an Observer.** The hub reports to an `Observer` after updating the state: the app turns it into webview events, the tray and notifications (`src-tauri/src/observer.rs`), the CLI into its dashboard or log lines. Notification texts and translations stay in the app.
- **One device owner.** Only the acquisition thread touches the bus. Everything else sends an `AcqCommand` over a channel; replies come back on a one-shot channel. This covers identify, rescan, interval and channel changes, relay set and pulse, and the Sensor Module's outputs (reading input C is a bus call too, so also the acquisition thread's).
- **Sensors on two channels.** The bridge's I²C switch has channels 0 and 1, and both may carry sensors (for example a Climate Module on 0 and tags on 1). `climate::Sensors` probes each part on each channel and names the module from the parts found. Every reading, sensor source, alert, export row and history series carries its channel; channels measured in one cycle share the timestamp. Parts are probed again every minute, and a part that fails three times in a row is dropped.
- **Measurement cycle.** A channel takes about 1 s because its sensors convert in parallel; channels are measured one after the other. `Sensors::measure_with` calls an idle hook while it waits, so relay commands run within about 25 ms instead of after the cycle. When the hook used the bus, the cycle re-selects the I²C switch channel.
- **Modules on their own clock.** The CO2 Module measures at the end of its channel's cycle when due (at most every 16 s, through the same idle hook), the SGPC3 every 30 s on a fixed grid and the GPS every 5 s; the last two, and input C every 25 ms, are served from the wait loop between cycles (`Sensors::service`, `background_due`). A reading carries the latest CO₂ and VOC values only while they are fresh (60 s and 90 s), so a stalled sensor shows as missing, not as a frozen value. Sensor state that must survive a restart (`lp8-channel<N>.txt`, `sgpc3-channel<N>.txt`) goes to `AcqConfig.state_dir`, the data folder.
- **Startup.** The app starts with no window; the dashboard webview is created on demand and destroyed when closed. It opens 1060 by 820, within the screen's work area (`window::initial_size`), so the sidebar fits with a dozen modules (the user, 2026-10-19). Development instances (`--simulate` or `TOWER_BRIDGE_DATA_DIR`) skip the single-instance check, so they can run next to an installed copy.
- **Update notices.** `src-tauri/src/update.rs` asks GitHub's API (`releases/latest`, which skips drafts and pre-releases) a minute after the start and then once a day, an hour after a failure. A newer version shows as the tray's first item, a Dashboard banner (closed per version, in localStorage) and one notification per version (`update-notified.txt` in the data folder); each opens the release page, built from the checked tag. Nothing is downloaded or installed: the user chose notices over in-app installs (2026-10-23). `check_for_updates` (on by default) stops the daily check; **Check now** works regardless. `TOWER_BRIDGE_UPDATE_URL` points the check at a local JSON file (`{"tag_name": "v9.9.9"}`) for testing; `cargo test -p tower-bridge -- --ignored asks_github` tries the real request.
- **Settings.** `settings.json` uses snake_case serde. On load, `snake_case_keys` converts files from older camelCase builds. `SETTINGS_VERSION` triggers upgrade steps; see `ChartStyles::upgrade` and `upgrade_ms_v5`. `ServiceState::apply_settings` diffs the old and new settings and applies only what changed.
- **Storage.** The `readings` table holds one row per timestamp and device in SI units; NULL means the sensor failed. History queries bucket rows to about 1000 points and return columns ready for uPlot. Buckets of whole hours (spans from about three weeks) read `readings_hourly` instead: per hour and channel the sum, count, min and max of each metric. `Store::insert`, `insert_many` and retention recompute the affected hours from `readings`, so anything else that writes `readings` must call `hourly::refresh` too. Further sensors on a channel have the same pair of tables (`sensor_readings`, `sensor_readings_hourly`, refreshed with `hourly::refresh(.., Some(sensor))`), and `source_log` records which module carried which sensor since when, for the exports; retention keeps of it the record in force at the cutoff and those after.
- **Relay.** The state is `Option<bool>`: `true` is the T direction (green LED), `false` the F direction (red LED), and `None` is unknown (after power-up, since the relay is latching). On the wire unknown is `null`. A pulse switches, waits `duration_ms` measured from the moment the coil switched, then switches back. Clicking the running pulse again ends it early.
- **Sensor Module.** `SensorModule` is looked for at 0x3E on both channels like the relay (every minute while sensors are measured, on every 2 s retry while there are none, as for the relay; once found, its configuration register is checked every minute). The state is an `Option<SensorModuleInfo>`, live only: `AcqEvent::Io`, `ServiceState.io`, the webview event `io-state`, MQTT, REST, MCP and `watch`; nothing goes to SQLite, and `io.read_input_c` is a new settings key only, so `SETTINGS_VERSION` stays 6. The outputs are static, not a pulse: a module whose configuration register already reads `0x02` is taken over without switching anything, any other starts with every output off (`0xFF`), and quitting leaves them as they are. `SetIo` is served from `measure_idle` like the relay's commands; `SetReadInputC` is handled in `wait`, so during a measurement cycle it takes effect at the end of the cycle. Input C is the FT260's GPIOE, read by `I2cBus::header_p7` every 25 ms only while `io.read_input_c` is on (off by default: the pin has no pull, so an open terminal floats); a level counts after two equal reads. `c_status` (`disabled`, `not_available`, `unsupported`, `ok`) tells a front end why there is no level.

### Frontend

- Svelte 5 runes. State lives in `live.svelte.ts`, which loads a snapshot and then follows backend events.
- Alert limits show as a light red band over the values beyond them, drawn under the lines (uPlot `drawAxes` hook), with a faint line at the limit. They do not widen the y range, so a band appears only when the data comes near it. The user chose bands over the earlier dashed lines, which looked like the min and max lines (2026-10-18).
- Charts use uPlot through `TimeChart.svelte`. All charts on a page share a `ChartGroup`:
  - a plain drag pans and Shift+drag selects a range;
  - zoom needs Ctrl/⌘ with the scroll wheel, or a pinch, so plain scrolling still scrolls the page;
  - panning stays within the stored data.
- Chart line colours come from the 8-colour palette in `src/lib/palette.ts`, with separate light and dark values. These values passed the dataviz validator, so re-validate any change. The status colours (good, warning, critical) are reserved for status and are never used as series colours.
- The Dashboard layout (panel order) is kept in localStorage. The TOWER Bridge Module card is not a panel: it always comes last and cannot be dragged (the user, 2026-10-17). The GPS card comes before the NFC card (layout v3 moves it in saved orders). The Inputs and outputs card comes right after the Relay card (`DEFAULT_ORDER`; `mergeOrder` puts it there in saved orders). Its 4.7 kΩ label is built with `fmtNumber`, so Settings, Decimal separator applies to it (the user, 2026-11-25); "Off" and "56 Ω" are the same everywhere.
- While the bridge works, the Dashboard shows only what is connected now: a module unplugged since has no line and no panel; its readings stay on the Data page, named "Climate Module R1 (disconnected)" from the module last seen there (`rememberSources`, kept in localStorage) (the user, 2026-10-18).
- The top of the sidebar is the HARDWARIO TOWER logo (`src/assets/hardwario-tower.svg`, the `-reversed` file with white for grey in dark mode), only its symbol on the rail (the user, 2026-10-19).
- The sidebar folds to an icon rail with "‹ Collapse" at its very bottom, a "›" there on the rail (the user, 2026-10-18; remembered in localStorage). It lists the connected modules A to Z, short names, no relay state; the Bridge Module card lists them by I²C channel, A to Z within a channel (the user, 2026-10-18).
- The GPS card's map is offline: `src/assets/map/world.json` (7.4 MB, about 1.5 MB compressed in the binary) is fetched only when a GPS card shows a position. It holds Natural Earth countries, lakes, rivers and populated places; `npm run map:build` rebuilds it from the sources named in `scripts/build-map.mjs`. Zoom levels match web maps (256 px tiles), so Natural Earth's `min_zoom` decides which places and rivers show.
- Settings rows keep the label left and the value right: menus size to their content, numbers and free text are right-aligned in their fields, text fields 230 px wide (the user, 2026-10-19).
- The relay card's buttons centre each symbol in a 16 px slot and left-align the label after it, so symbols and labels line up down each column (the user, 2026-10-19).
- **The drag handle is the rightmost tool** in every card header (the user, 2026-10-17).
- **State never changes the font weight.** Active, current, selected or pressed items show it with colour, background, a border or an indicator. Bolder text is wider, so buttons grow and menus reflow (the user noticed it in the relay card and the manual's contents).

## Conventions

- **MQTT:** the app is only a client (rumqttc) of the user's broker; there is no built-in broker (rumqttd was removed on 2026-10-17: barely maintained, 157 crates, and it could not be stopped without an app restart). The client is replaced whenever its settings change. Publishing goes through `mqtt::Publisher`, which tracks its retained topics so it can clear them. The tests use a tiny broker in `mqtt.rs` (`TestBroker`), not a real one.
- **MQTT topics:** `{prefix}/{metric}/{channel}`, e.g. `tower/temperature/0`; the relay is `{prefix}/relay/{channel}` with `/set` and `/pulse` below it. The channel is always present (topics must not change when a second sensor appears), and topics never name hardware. Agreed with the user on 2026-10-17. One exception since 2026-11-23 (GitHub issue #2, agreed with the user): every sensor also publishes one level down, `{prefix}/{metric}/{channel}/{sensor}`, named by its part and address (`tower/humidity/0/sht20-40`), so two sensors of one quantity on a channel can be told apart; the two-level topic stays the channel's primary value. The sensor level names a part, never a module, so a module named differently keeps its topics. The Sensor Module is `{prefix}/io/{channel}/vdd|a|b|c`, with `/set` below `vdd`, `a` and `b` and none below `c` (an input); agreed with the user on 2026-11-24.
- **JSON:** keys are lowercase snake_case everywhere: REST, MQTT payloads, MCP, `settings.json`, Tauri IPC. Durations are integer milliseconds with an `_ms` suffix (`duration_ms`, `pulse_duration_ms`). Enum values are snake_case too. Names defined by a protocol keep their spelling (MCP `structuredContent`).
- **No em or en dashes.** This applies everywhere: code, comments, docs, UI texts and commit messages. Use a comma, a semicolon, a colon or parentheses, or split the sentence. A plain hyphen is fine. `src/repo.test.ts` fails on any long dash.
- **I²C:** write "I²C" in UI texts and docs, and `i2c` in identifiers.
- **Product names** keep their capitals: TOWER Bridge Module, TOWER Climate Module, TOWER Relay Module. The tags' full names are TOWER Humidity Tag, TOWER Temperature Tag, TOWER Lux Meter Tag, TOWER Barometer Tag and TOWER VOC-LP Tag (the user, 2026-10-18; on 2026-10-17 it was HARDWARIO). The NFC Tag is the TOWER NFC Tag. Dashboard cards are titled by what they do: "Relay" (translated), "NFC", "GPS", "Inputs and outputs" for the Sensor Module (the user, 2026-11-24); the TOWER Bridge Module card keeps its name (the user, 2026-10-18). The other modules are the TOWER CO2 Module, TOWER GPS Module and TOWER Sensor Module (full name in the Bridge Module card, the ⓘ and CLI text; "Sensor Module" in the sidebar and legends). The Bridge Module card and the ⓘ data sources show the full names (`productName` in `src/lib/source.ts`), the card with the revision set small; tight places (legends, tray, status, the sidebar) use the short ones.
- **Five languages:** English, Czech, Slovak, German, Polish. Every UI text goes into all five files in `src/lib/i18n/`; a test checks that the keys match. Tray and notification texts are in `src-tauri/src/i18n.rs`.
- **Rust:** edition 2024; `unwrap` and `expect` are denied by clippy outside tests. The core crate must not depend on Tauri.
- **Comments** explain why, not what, at the density of the surrounding code.
- **Settings migrations:** when a default or a format changes for existing users, bump `SETTINGS_VERSION`, add an upgrade step and test it with a file from the previous version.
- **The CLI:** English only. Data on stdout, messages on stderr as `error: ...` with an optional `hint: ...` saying the way out. Exit codes 0 ok, 1 error, 2 usage, 3 busy, 4 not found, defined in `main.rs` (`exit`) and listed in `docs/cli.md`; return them with `crate::failure(code, message, hint)`. `--json` prints the API's JSON (one object, or NDJSON with a `type` field for streams). Full product names in text output, short ones in the dashboard. Every new command gets an assert_cmd case in `crates/tower-bridge-cli/tests/cli.rs`, run against `--simulate` in a temporary `--data-dir`.

## The user manual

The manual is part of the product. It ships inside the app (the Manual tab) and is written in `docs/manual/<lang>.md` for all five languages.

- **Update it with every user-visible change, in all five languages, in the same change.** Use the exact UI labels from `src/lib/i18n/`.
- **Headings** are `## Title {#id}`. The ids are English, stable and the same in every language, because links and the table of contents use them.
- **Diagrams** are SVG files in `docs/manual/diagrams/`. They are inlined in the app, so they follow the theme.
  - Style them with the `mg-` classes and CSS variables with fallbacks. Presentation attributes cannot use `var()`; use `style`.
  - A `<text data-i18n="relay.pulseTrue">` element shows that UI label in the reader's language.
  - Keep other text language neutral, or number the callouts and explain them in the Markdown.
- **Screenshots** are `docs/manual/images/<lang>/<name>.webp`, each with a `.dark.webp` twin. Regenerate them with `npm run manual:screenshots`, never by hand. The README shows the English ones, so renaming or dropping a shot means updating the README too.
- **Tests** in `src/lib/manual.test.ts` check that:
  - all manuals have the same sections and images;
  - the UI labels in `LABELS` appear verbatim in each manual;
  - every diagram label has a translation.

  When a label is renamed in the app, the test points at every manual to update.

## Rules for agents

- **Commit only when the user asks.** End commit messages with the attribution line requested in the session.
- **Respect the user's running copy.** The user runs TOWER Bridge from `/Applications` or from `./target/debug/tower-bridge` with their real data, and it holds the bridge and the data folder's lock.
  - Never kill or restart it unless the user asks.
  - Test with `--simulate` or `TOWER_BRIDGE_DATA_DIR=<temp dir>` (the CLI also takes `--data-dir`), and stop test instances by PID. A CLI command on the real data folder goes through the user's app (its API server) or refuses with exit code 3.
- **Only one program can open the FT260 at a time.** While the user's app holds it, CLI commands on the real data folder go through its API server or refuse (exit 3), and `toolbox` refuses. Ask before freeing it.
- **Keep TODO.md current.** List what is in progress, what comes next and what waits on hardware or a decision, so the next person can continue without a handover.
- **Record key learnings.** When you find a hardware quirk, a library pitfall, or a decision whose reason is not obvious from the code, add a dated bullet below in the same change.
- **Update the docs with the code:** README, `docs/*.md`, CHANGELOG and the manual.
- **Ask before deciding user-facing names and protocols:** MQTT topics, JSON fields, UI wording. The user has firm preferences: see the conventions above.

## Key learnings

Newest at the end. One bullet per learning, with the date and the reason.

- 2026-10-17. FT260 output and feature reports are padded to 64 bytes; macOS accepts this, as Windows requires. hidapi opens the device exclusively, so enmon, HARDWARIO Playground and this app exclude each other.
- 2026-10-17. Climate Module R1 is SHT20 (0x40) + TMP112 (0x48) + OPT3001 (0x44) + MPL3115A2 (0x60). R2 replaces SHT20 and TMP112 with SHT30 (0x45). Revision detection uses command writes (soft reset), not read probes.
- 2026-10-17. The Relay Module uses a TCA9534A at 0x38 to 0x3F (0x3B, 0x3F on the module) or a TCA9534 at 0x20 to 0x27 (0x23, 0x27). Probe both.
- 2026-10-17. The relay's left and right markings are swapped in hardware, so the states are named `true` and `false`, never left and right.
- 2026-10-17. Relay commands sent during a measurement used to wait up to a second. Serving them from the idle hook in `measure_with` fixed apparent "lost" MQTT commands.
- 2026-10-17. A pulse must be timed from the moment the coil switched, after the 300 ms recharge, not from when the command arrived; otherwise short pulses end early. There is a regression test.
- 2026-10-17. The sensor tags on channel 1 use the same chips as Climate Module R1, minus the TMP112: Humidity Tag SHT20 0x40, Lux Meter Tag OPT3001 0x44, Barometer Tag MPL3115A2 0x60. Use `tower-bridge-cli toolbox --channel 1 i2c-identify` to check.
- 2026-10-17. axum 0.8 writes path parameters as `/{param}`; the old `/:param` panics at startup.
- 2026-10-17. rust_xlsxwriter 0.100 returns a `Result` from `add_worksheet_with_constant_memory()`.
- 2026-10-17. TypeScript 7 lacks the compiler API that svelte-check uses; stay on TypeScript 6.0.x until svelte-check supports it.
- 2026-10-17. WebKit squeezes an empty flex item to zero width when its neighbour's text overflows. Status dots need `flex-shrink: 0`, or they turn into a thin bar.
- 2026-10-17. Cards must not use `overflow: hidden`, because it clips popovers such as the ⓘ source info. The red alert edge is an inset `box-shadow`.
- 2026-10-17. Simulated mode keeps its data and settings in `<data dir>/simulated/`, apart from real data.
- 2026-10-17. In SVG, `marker-end` marks only the last vertex of a path; draw every arrow as its own path.
- 2026-10-17. Chrome's DevTools `Page.captureScreenshot` encodes WebP, and `clip.scale: 2` renders sharp 2x images; no image tools are needed. Headless Chrome `--screenshot` with virtual time does not run smooth scrolling; use Playwright for anything interactive.
- 2026-10-17. Shell heredocs and some editing tools turn a backslash-u escape (such as the one for U+2013) into the character itself, which then trips the dash test. Write such escapes from Python, doubling the backslash.
- 2026-10-17. Climate Module R1 and the Humidity Tag share the SHT20 at 0x40; only the TMP112 tells them apart. A channel is named a Climate Module from its set of parts, and the SHT20 is the thermometer only when there is no TMP112 (or SHT30).
- 2026-10-17. Probing absent parts is harmless between measurements (soft reset writes and ID reads), so the periodic probe can run next to a working Climate Module and find a tag plugged in later.
- 2026-10-17. SQLite cannot change a primary key in place: adding the channel to `readings` meant copying into a new table (schema migration 2); the alert log only needed `ADD COLUMN`.
- 2026-10-17. A broker replays retained messages to a client whenever it subscribes (also after a prefix change), with `retain` set. Retained commands are therefore ignored; act only on live ones.
- 2026-10-17. The API server runs a current-thread tokio runtime: any backend call that waits for the bridge must go through `blocking()`, or every other request stalls.
- 2026-10-17. With `#[serde(default)]` on a struct, a missing `version` field reads as the current version and silently skips migrations. The loader inserts version 1 when the key is missing.
- 2026-10-17. Svelte 5 `$state` deep-proxies large objects such as a whole History. Use `$state.raw` for data that is replaced whole, and depend on a derived key rather than an array prop that is rebuilt on every render (uPlot otherwise redraws on every reading).
- 2026-10-17. macOS and Linux render the app with WebKit, Windows with Chromium. WebKit-only layout bugs (like the flex squeeze above) show up only in `npm run test:ui:webkit` (Playwright's WebKit) or on a Mac.
- 2026-10-17. uPlot leaves series with `show: false` out of drawing, bands, cursor points and the y auto-range, so hiding a chart line needs no data changes (`TimeChart` `lines[].hidden`).
- 2026-10-17. There is no prettier config or dependency: the TypeScript and CSS style is prettier with `--print-width 120`; Svelte files are not run through prettier, and neither is Markdown (hand-written, with compact `|---|---|` tables; prettier would pad every table and re-indent code blocks in lists). A plain `npx prettier --write` rewraps everything at 80 columns, and objects it splits stay split even after a later run at 120 (prettier keeps an object expanded when a newline follows its `{`).
- 2026-10-17. The FT260 reports no USB serial number (hidapi gives none; `tower-bridge-cli toolbox scan` shows `serial=-`), so the app names every bridge "ft260" and cannot tell two apart. Discovery opens the first usable one in enumeration order.
- 2026-10-17. Charts live on the Dashboard only; the History page duplicated them and became the Data page (table, custom range, export) at the user's request.
- 2026-10-17. Manual screenshots have no reserved size, so a lazily loaded one grows while the page scrolls to a chapter and pushes the chapter away. They load eagerly, and a jump waits for them. During a jump the contents keep the clicked chapter; letting the scroll spy run would sweep the highlight through every chapter passed. Never change the font weight of the active entry: wider text reflows the menu.
- 2026-10-17. The NFC Tag is an NXP NT3H2111 (NTAG I²C plus). HARDWARIO tags answer at 0x08 (as twr-sdk expects), not at the chip's factory default 0x55; the address is stored in block 0. A bare one-byte read does not find the chip, so `i2c-scan` misses it; `toolbox nfc-scan` finds it at any address. It wants a STOP between writing the memory address and reading a block (no repeated start). Never write block 0: a wrong byte moves the chip or locks it for good. The URL goes into user memory from block 1 as `03 len <URI record> FE`; each block needs about 5 ms of EEPROM programming. Verified on a real tag: read, write and a byte-exact restore.
- 2026-10-17. The Temperature Tag's TMP112 sits at 0x48 like the Climate Module R1's thermometer; on one channel they collide (both answer every read). Its alternative address 0x49 needs R4 fitted and R5 removed.
- 2026-10-17. The TOWER CO2 Module's LP8 datasheet ("LP8 sensor module specifications and integration guideline" v1.02) is published by Senseair. Report Filt_CO2_Pres (0xAA), the value the accuracy is specified for; write back the 23-byte sensor state every time, or the filters and ABC start over; keep 16 s between measurements; ask for ABC (control 0x70) every 8 days. The module's TCA9534A is switched by its direction register with the output latch at 0 (output = line low = on); the SC16IS740 crystal is 13.56 MHz, so the divisor for 9600 baud is 88. twr-sdk recharges the capacitor for 5 s before each measurement because it targets batteries; on USB the capacitor stays on charge.
- 2026-10-17. The SGPC3 on the VOC-LP Tag must be switched to ultra-low power (`set_power_mode 0`) before `init_preheat` when it is read every 30 s; the default mode's algorithm expects 2 s. It reads 0 ppb while preheating, which is not a value.
- 2026-10-17. The GPS Module's SAM-M8Q sends NMEA on I²C by default; over the FT260 (about 25 ms per transfer) reading that stream is too slow, so the app switches the port to UBX output and polls UBX-NAV-PVT. Its expander at 0x21 is generic, so a GPS Module counts only once the receiver at 0x42 answers.
- 2026-10-17. TCA9534 expanders and the NT3H2111 do not acknowledge a bare one-byte read, so `i2c-scan` falls back to writing register pointer 0. `i2c-read` and `i2c-write` in the CLI help with new modules.
- 2026-10-17. An inline grid (`display: inline-grid`) with `1fr` button columns sizes every such column to the widest button, which gives equal buttons with aligned edges without fixed widths (the relay card). Subgrid and container queries would be neater but need Safari 16, newer than the WebKit of macOS 11, the app's minimum.
- 2026-10-17. Natural Earth's populated places have English, German and Polish names but no Czech or Slovak ones; the map builder takes those from Wikidata labels by the places' `WIKIDATAID` (CC0). The NE `NAME` is the English exonym ("Prague"), so the builder stores a language's name only where it differs.
- 2026-10-17. Vitest 5 caches transformed modules in `node_modules/.vitest-cache`, including the result of `import.meta.glob`; a new file that matches a glob (such as a new manual screenshot) stays invisible to the tests until that folder is deleted.
- 2026-10-18. A background job in the acquisition wait loop must move its next time on even when it cannot run (its channel cannot be selected); a job that stays due is served again at once, forever. Unplugging the bridge with a VOC-LP Tag or GPS Module attached spun the thread at 100 % CPU and it never reconnected. `Sgpc3::missed`, `GpsModule::missed` and `Flow::Lost` fix it, with a regression test that unplugs a simulated bus.
- 2026-10-18. An empty measurement cycle counts as failed only when parts reported errors: a CO2 Module charging its capacitor (first minute) or a VOC-LP Tag preheating (five minutes) has nothing to report yet, and counting those cycles made a bridge with only such modules reconnect forever.
- 2026-10-18. rumqttc 0.25: dropping the link must not stop its thread before the queued messages and the disconnect went out (only one request is sent per poll); wait for `Outgoing::Disconnect`. Its `TlsConfiguration::default()` panics when one system certificate cannot be loaded, so the app builds the rustls config itself.
- 2026-10-18. rusqlite's `execute_batch` steps a statement once, and `PRAGMA incremental_vacuum` frees one page per step: step it to the end, or the file never shrinks. `SELECT MIN(ts), MAX(ts)` scans the table; two subqueries use the index.
- 2026-10-18. axum 0.8's `serve` has no header or idle timeout; the API server wraps the listener (`axum::serve::Listener`) to cap connections and close idle ones. Hyper keeps reading while a handler runs, so the idle timeout must be longer than any answer takes (30 s).
- 2026-10-18. An error returned from Tauri's `setup` ends in a panic that cannot unwind on macOS, with no message and no log. `setup` shows a native message box and exits instead.
- 2026-10-18. Queued relay commands are coalesced, the last one wins: each switch takes 300 ms or more, and a burst (a looping automation, many API calls) used to keep clicking long after the callers gave up.
- 2026-10-18. On the GPS Module (schematic rev 1.2) only P0 (receiver supply), P3 and P5 (LEDs) and P7 (backup supply) of the TCA9534 are connected. Until the receiver answers, only those are outputs, since 0x21 may be another device.
- 2026-10-18. A popover sized `width: max-content` with a `max-width` lets unbreakable text spill out of its box. Give long text places to wrap (the ⓘ data path wraps between its "→" steps), and open popovers toward the side with room, since the scrolling `<main>` clips anything that sticks out (`ColorPicker`, `SourceInfo`).
- 2026-10-18. Every duration in JSON is integer milliseconds with `_ms` (`cooldown_ms`, `sample_interval_ms`, MCP `repeat_after_ms`). Settings version 6 converts the older `_s` keys before deserializing, since serde would otherwise drop them silently and fall back to the defaults.
- 2026-10-18. Third-party notices: `scripts/notices.mjs` walks `cargo metadata` (normal dependencies only, filtered to the four shipped targets) and the module ids of a `vite build` (only what is in the bundle). The Unicode license repeats the MIT wording and some crates ship one file with both MIT and Apache texts, so a text can match several licenses; a file of the chosen license alone wins. A dual-licensed crate is listed under MIT where it allows it. The file quotes license texts verbatim and is exempt from the dash test.
- 2026-10-18. GitHub Actions on Node 20 are past end of life: checkout, setup-node, upload-artifact and download-artifact need v7 or later (download v8), action-gh-release v3. Actions are pinned to commit SHAs with the version in a comment; `dtolnay/rust-toolchain` pinned to a commit needs `toolchain: stable` spelled out. Look SHAs up with `git ls-remote https://github.com/<repo> 'refs/tags/<tag>^{}'`.
- 2026-10-18. The hourly summary is recomputed from the hour's readings on every insert (at most 1800 rows per channel at the 2 s minimum interval, under a millisecond) instead of being updated incrementally: `INSERT OR REPLACE` does not fire delete triggers, and a deleted minimum cannot be undone incrementally. Batches refresh each hour once at the end; a test that inserts thousands of rows one by one is slow for that reason. The 30-day chart query fell to about 1 ms per channel.
- 2026-10-18. A scroll box with a sticky header or column keeps its scrollbar clear of them with `::-webkit-scrollbar-track { margin-top: ... }` (or `margin-left`), sized from the sticky cell (the Data table). It works in WebKit and Chromium because `app.css` styles `::-webkit-scrollbar`; setting the standard `scrollbar-width` or `scrollbar-color` anywhere would make Chromium ignore all of it. Headless Chrome hides scrollbars: check with Playwright's `ignoreDefaultArgs: ["--hide-scrollbars"]`.
- 2026-10-18. The instance lock is `std::fs::File::try_lock` (flock on Unix, LockFileEx on Windows): it conflicts per open file, also within one process, and dies with the process. Windows does not let another process read a locked file, so the holder's name in the lock file is shown only on Unix. Probing the lock (`InstanceLock::holder`) takes it for an instant, so `acquire` retries for a moment before calling a folder taken. A test that starts `run` in the background waits for its lock before running other commands, which would otherwise open the bridge in a session of their own.
- 2026-10-18. The CLI dashboard sends tracing into a ring buffer shown in its log pane (`tui::LogBuffer`, a `MakeWriter`): anything on stderr tears a raw-mode screen. The bridge is opened before `ratatui::try_init`, so a failure prints as a normal error; Ctrl+C arrives as a key in raw mode, SIGTERM through `ctrlc`.
- 2026-10-18, corrected 2026-10-19. A GPS Module is announced only once its receiver answers, because its expander's address (0x21) is generic. On a real module the receiver acknowledges CFG-PRT about a second after power-up but leaves NAV-PVT polls unanswered for 10 s to more than 2 minutes, so the acknowledgement confirms the module (shown as searching until the first report). `status` in a short session may still miss it; `gps` waits up to 12 s for it.
- 2026-10-18. `Terminal::new(TestBackend)` cannot fail (its error is `Infallible`): write `let Ok(terminal) = ...;` without `else`, or clippy flags an unreachable branch.
- 2026-10-18. Long-span history reads the hourly summary only for the whole hours inside the range and the readings for the parts of the first and last hour; summarizing whole edge hours counted readings outside the range (custom ranges, MCP statistics, time zones off the hour). `Store::open` also summarizes the hours an older build recorded without the table, which otherwise stayed gaps for good.
- 2026-10-18. `npm run notices` sorts by code points: `localeCompare` follows the locale, and Czech sorts "ch" after "h", so the file differed between machines and failed the CI check.
- 2026-10-18. A relay pulse ends with the program: stopping the service (quitting the app, `run`, the dashboard) switches a running pulse back, and a failed return is tried again every second, five times. A latching relay left switched over would keep a heater or a pump running. Without sensor modules the NFC, GPS and bridge-count probes run once a minute, not on every 2 s retry, or relay commands wait and pulses run long.
- 2026-10-18. "Open at Login" belongs to the program that turned it on (`open-at-login.txt` in the data folder). Re-registering on every start used to move the login item to whichever copy started last, a debug build or another download included; now only that program, or one moved from a path that is gone, re-registers, and never a build under `target/`.
- 2026-10-18. tauri-build links the Visual C++ runtime statically but the Universal CRT dynamically (`build.windows.staticVCRuntime`, the default), overriding `+crt-static`: the app imports `api-ms-win-crt-*`, which every Windows 10 and 11 has. The release check rejects only `vcruntime` and `msvcp`; the CLI (no tauri-build) links everything statically.
- 2026-10-18. MQTT subscribes to the command topics only while control of the relay and the Sensor Module's outputs is allowed (the setting is "Allow control of relay and outputs"), and warnings about ignored messages come at most once a minute (`mqtt::warn_rarely`): anyone who can publish on the broker could otherwise fill the log.
- 2026-10-18. Edge readings of a long-span history are two index ranges (`ts >= ? AND ts < ?` twice, joined by OR, which SQLite plans as MULTI-INDEX OR); one range with `AND (ts < ? OR ts >= ?)` inside scanned the whole span (290 ms instead of 23 ms on a year). A test checks the query plan.
- 2026-10-19. svgo 4 with `multipass` bends outlines through `convertPathData`'s `convertToQ` (cubic to quadratic): up to 0.08 viewBox units on the HARDWARIO TOWER logo (the O of TOWER), and `floatPrecision: 2` lets `makeArcs` bend the symbol's circles by 0.145. `scripts/svgo.config.mjs` turns `convertToQ` off and keeps 3 decimals; the outlines then stay within 0.007 units (the source paths' closing gaps). Check a new SVG by sampling both outlines with `getPointAtLength` in a browser: pixel diffs alone mislead, since Chrome draws arcs and Béziers slightly differently.
- 2026-10-19. Windows binaries are signed in a `sign` job of their own (Azure Artifact Signing, OIDC through `azure/login`, environment `signing`), not in the build jobs: only those few steps can then get the OIDC token, never the npm and Cargo build scripts. Artifact Signing certificates live about three days, so a signature without its RFC 3161 timestamp stops validating soon after; the job verifies status, signer and timestamp of both exes. The unsigned Windows builds travel as `unsigned-*` artifacts, which the release leaves out.
- 2026-10-19. macOS signing follows the Windows pattern: the build job makes an ad-hoc signed app without any secret, and `sign-macos` imports the Developer ID certificate into a temporary keychain, signs (hardened runtime, timestamp), notarizes with `notarytool` and an App Store Connect API key, and staples the app and the dmg. Only the Account Holder can create a Developer ID certificate (the App Store Connect API answers 403, "can only be performed by the Account Holder"); notarization works with any key of Developer access or more. A bare CLI binary can be notarized (submitted in a zip) but not stapled.
- 2026-10-19. New GitHub repositories send the immutable OIDC subject, with the owner and repository IDs: `repo:hardwario@28539912/tower-bridge@1425884115:environment:signing`, not `repo:hardwario/tower-bridge:...` (`gh api repos/hardwario/tower-bridge/actions/oidc/customization/sub` shows the prefix). The Azure federated credential must name that subject; with the short form the v1.0.0 signing failed with AADSTS700213.
- 2026-10-19. Two release pitfalls found by v1.0.0: a GitHub expression `cond && '' || 'x'` never yields the empty string (it counts as false, so the Linux CLI archives were named unsigned and left out); use `format()` or a non-empty value in both branches. Artifacts do not keep file modes, so a binary passed between jobs loses its executable bit (the macOS CLI); `chmod` it before packing. The draft-release job now fails unless all eight release files and their checksums are present.
- 2026-10-19. On macOS the notification plugin posts through `NSUserNotificationCenter` (deprecated since macOS 11), which on macOS 26 delivers nothing and never asks for permission; the app never even appeared under System Settings, Notifications. `notify/macos.rs` uses the UserNotifications framework instead (objc2-user-notifications): permission requested at every start (macOS prompts once), a delegate that shows banners while the app is in front (otherwise hidden) and opens the dashboard on a click. The framework works only in an app bundle (an unbundled `cargo run` gets an exception), and macOS refuses ad-hoc signed bundles with "Notifications are not allowed for this application": test notifications with a Developer ID signed build.
- 2026-10-19. Open at Login on macOS 13+ is `SMAppService.mainAppService` (`autostart/macos.rs`): listed by name and icon under Open at Login, where the plugin's launch agent showed as "HARDWARIO a.s., 1 item" under Allow in the Background. It starts the app without `--autostart`; that only matters on a first run, which a login start never is. A registration macOS refuses (an unsigned build) falls back to the launch agent; an item switched off in System Settings (`RequiresApproval`) opens the Login Items pane.
- 2026-10-20. To preview the README as GitHub shows it, render it with `gh api markdown` in mode `markdown` (mode `gfm` turns every newline into `<br>`, as in comments) and wrap it in github-markdown-css. GitHub keeps `<picture>` with a `prefers-color-scheme` source, `align`, `valign`, `width` and `<br clear="right">`, but wraps each `<img>` in a link and switches themes with its own `themed-picture` script, so a static copy of the HTML always shows the light image. On github.com the `<picture>` source can follow the system's dark mode while GitHub shows a light page (seen 2026-10-20): the reversed logo's white HARDWARIO vanished. The logo is therefore one image readable on both (the normal logo's grey wordmark); a screenshot in the other theme only looks off.
- 2026-10-20. The CLI dashboard screenshot runs the dashboard in a pseudo-terminal from Python's `pty` (no native node-pty) and replays its output in xterm.js. xterm draws bold text in bright colours by default (`drawBoldTextInBrightColors`), which turned the bold black title in the grey status bar grey too. Braille, the dashboard's chart lines, comes from a fallback font and looks dotted: xterm's custom glyphs cover only box drawing and block elements, in the WebGL addon too.
- 2026-10-20. AVG (and Avast, the same engine) held the signed v1.0.1 exe at its first start with "Suspicious file found" and uploaded it to its lab: that is CyberCapture, which judges rare files by how often they have been seen, not by the signature. The signature itself was fine (checked on the published file: Authenticode hash, signer, chain to Microsoft's Identity Verification root, RFC 3161 timestamp inside the three-day certificate). Each release is a new file, so submit its exes to https://www.avg.com/en-ww/report-false-positive (or Avast's form) when it is published.
- 2026-10-23. In-app installs were weighed and left out: Tauri's updater plugin installs on Windows only through an NSIS or MSI installer (not the portable exe), and on macOS needs a `.app.tar.gz` packed from the notarized app in `sign-macos` plus a minisign key of its own. The app only says that a newer version is out.
- 2026-10-23. Rust's `Instant` stands still while a Mac sleeps (`CLOCK_UPTIME_RAW`), so a daily timer on it can take weeks on a laptop that sleeps most of the day. The update check keeps its schedule in `SystemTime` and looks every 10 minutes.
- 2026-10-23. ureq 3 with only `rustls-no-provider` (and `unversioned_rustls_crypto_provider` set to aws-lc-rs, roots from `rustls-native-certs`) reuses the TLS stack MQTT already links: no ring and no webpki-roots, three new small crates. Its `json` feature would put `cookie_store` into Cargo.lock and the notices without building it, so the body is parsed with serde_json. GitHub's API refuses requests without a User-Agent and allows 60 an hour per address without a token.
- 2026-10-23. Release file names carry the version, so a new exe or AppImage is a new path; it takes Open at Login over only when the recorded program is gone (`autostart::ours`). The manual therefore says to delete the old file before the new one first starts.
- 2026-10-23. CI runs `scripts/check-version.mjs`, which wants the newest CHANGELOG heading to be the package version. A CHANGELOG entry for unreleased work therefore comes with the version bump, as `## 1.1.0 (unreleased)`; only a tagged build refuses "unreleased".
- 2026-11-10. A relay pulse is due when either clock says so (`PendingPulse::left`): `Instant` stands still while a Mac or a Linux machine sleeps, so a pulse timed by it alone ended as much later as the sleep lasted, while the API already showed its end. The wall clock can only end a pulse early (a clock set forward), the safe direction for a latching relay.
- 2026-11-10. Settings: `Settings::save` keeps the keys of the file it does not know (`keep_unknown`, after the same JSON upgrade steps as loading, so the removed broker settings still go). An older build next to a newer one (a CLI archive next to the app) used to drop the newer settings. A file saved by an older build carries the older version, so an upgrade step must also work when the keys added since are already in their new form.
- 2026-11-10. The API's connection guard used to reset its 30 s timer on every byte read, so headers sent a byte every 20 s held a slot for ever, and 64 such sockets blocked the API, before any token check. Now the first byte of a request starts the clock and only a response resets it; addresses on the network get at most 16 connections.
- 2026-11-10. The desktop app gets no `RunEvent::Exit` on SIGTERM unless it handles the signal (`ctrlc` in `setup`, which calls `exit(0)`; that goes through the main thread, so a second signal or 10 s later ends the process anyway, or a hung app would ignore `kill`). A pulse's switch-back retry moves both of its clocks a second on (`PendingPulse::retry`): with the wall clock past the pulse's end, all retries ran within milliseconds. Tauri never drops managed state (tao ends with `process::exit`), so the log writer's guard is taken out and dropped at the end of `shutdown`, or the last lines were lost.
- 2026-11-10. The hub stops before the acquisition, which then switches a running pulse back: the hub reads the acquisition's last events for MQTT only. It must not call the Observer then, since the app stops on its main thread and the tray waits for that thread.
- 2026-11-10. Dependency updates skip versions published in the last two days (`npm install --before=<date>` does that for the whole npm tree). `cargo audit` reads `.cargo/audit.toml`, which ignores the rustls-webpki 0.102 advisories: rumqttc 0.25.1 (the newest) depends on it only for an error type. azure/artifact-signing-action caches its tools by default (`cache-dependencies`), keyed by version only, so a build job could plant them for the signing job; it is off.
- 2026-11-10. uPlot passes the tick step to an axis's `values` callback (fifth argument, in the scale's unit: seconds on the time axis). A window over two days with ticks hours apart used to repeat the date on every tick.
- 2026-11-10. Two listeners for Escape on `window`: the one attached later (a popover) runs after the Dashboard's. The colour palette listens in the capture phase and calls `preventDefault()`, and the Dashboard ignores a handled key.
- 2026-11-10. Repository settings that guard the signing (set with `gh api`, the user's decision): the `signing` environment needs the approval of its reviewer, the person who releases (no admin bypass), the ruleset "Release tags" lets only admins create, move or delete `refs/tags/v*`, the ruleset "main" forbids force pushes and deleting `main`, the default workflow token is read-only, Actions cannot approve pull requests, and every action must be pinned to a full commit SHA (`sha_pinning_required`). A ruleset can let a role or a team through, not a single user: the role id of admin is 5 (`current_user_can_bypass` on the ruleset confirms it).
- 2026-11-23. A Climate Module R1 has no part of its own (twr-sdk `twr_module_climate.c`): its TMP112 0x48, SHT20 0x40, OPT3001 0x44 and MPL3115A2 0x60 are exactly a Temperature, Humidity, Lux Meter and Barometer Tag at their default addresses. The app calls them an R1 only when all four answer, and a setting per channel (`climate_r1`) settles four tags; see docs/hardware.md. Humidity Tag revisions per twr-sdk: R1 HTS221 0x5F, R2 HDC2080 0x40/0x41 (neither supported), R3 SHT20 0x40, R4 SHT30 0x44 (or 0x45).
- 2026-11-23. Further sensors (GitHub issue #2) are stored in tables of their own (`sensor_readings`, `sensor_readings_hourly`, `source_log`, schema 5), not as a new key column of `readings`: the channel's history goes on without a rebuild of the largest table, and an older CLI or app writing to the same database keeps writing and reading `readings` as before, without mixing a tag's values into the channel's averages. Settings gained keys only (`climate_r1`, `charts.<metric>.sensor_colors`, `hidden_sensors`), so `SETTINGS_VERSION` stays 6.
- 2026-11-23. Two identical chips at one address on one channel both answer every read, and the open-drain bus ANDs their bits (`bus::mock::SimCollision`); `i2c-identify` shows one chip. Measured with a Climate Module R2: next to a Lux Meter Tag the light read 415 lx in the room (plausible), covering either sensor gave 0 to 2 lx; next to a Barometer Tag the pressure read about 1 hPa low. The values alone do not show it; the raw readings' lowest bits do: all three zero in 1/8 of a lone sensor's readings, in (3/4)³ = 42 % of two ANDed (14 % and 42 % measured on the barometer). `climate::LowBits` keeps a score over the changed readings (3 up for three zero bits, 1 down otherwise, suspect from 72 down to 48), and a reading adds to it only while the last 32 changed readings hold 12 different values, so a steady reading flipping between two values is not taken for a pair.
- 2026-11-23. `acquisition::tests::pulse_switches_over_and_back` fails now and then (about one run in three, on `main` too): `started.elapsed() >= MIN_PULSE` against a pulse timed by the acquisition's own clock. Rerun it before suspecting a change.
- 2026-11-24. A detector that judges a sliding window at every reading multiplies its false alarm rate by the number of readings. The first `LowBits` took 22 zeros among 90 changed readings for a pair: a lone sensor gets there by chance in one window of 700 (0.14 %), 4320 windows a day at the default interval, and three in a row raised the warning. The eleven quiet minutes of the hardware test could not show it; the same set-up left running warned five times in the next hour (`OPT3001 at 0x44 gives garbled data` in the log), and a simulated month gave 5 to 19 warnings per part. A score that drifts down on a lone sensor and up on a pair (a sequential test) has a false alarm rate that falls exponentially with its threshold. Check such a threshold with months of simulated readings and several seeds (`low_bits_of_a_lone_sensor_stay_quiet_for_months`), not with a few hundred cycles.
- 2026-11-24. Two scores that feed each other are hard to reason about: the lowest bits' verdict used to add to the per-cycle suspicion score only on a changed reading, while every cycle took one away, so a pair whose reading repeated two cycles in three was never reported. `LowBits` now holds its own verdict with its own two levels (72 up, 48 down), and the per-cycle score (checksums, the die temperature) is reported from 6 until it is back at 0. What is known about a part that stopped answering is kept by time (`SUSPECT_HOLD`, five minutes), not by cycles: at a 2 s interval a part given up for garbled checksums was forgotten before the minute's probe found it again, and the warning came and went.
- 2026-11-24. `source_log` gets two records a minute for as long as a part comes and goes (two SHT at one address are given up and found again by the probe). Reading the whole table for its last record, on every change of the device state on the hub thread, took 1 s after a month of that and 6.5 s after half a year (debug build). `Store::log_sources` reads the last record only, exports the records of their range (`SourceNames::load`), and retention prunes the table. A new record's time is at least a millisecond after the last one's, so the log stays in order when the clock is set back.
- 2026-11-24. On the Bridge Module R1.1 the module connector's P4 and P5 are not connected (`bc-module-bridge-rev-1-1-sch.pdf` in hardwario/bc-hardware). A Sensor Module's terminals A (P4) and B (P5) can therefore not be read through the bridge, digitally or analog, and twr-sdk's 1-Wire (P5) does not work either; only the expander's outputs and input C (P7) do. The card, the MCP tool and the manual say so instead of offering what cannot work.
- 2026-11-24. P7 (CTS1) goes through R7 (0 Ω) to FT260 pin 9, DIO2, which is GPIOE once the UART is off (`A1 03 00` in `Ft260::initialize`). The GPIO report is `[0xB0, GPIO0-5 value, GPIO0-5 direction, GPIOA-H value, GPIOA-H direction]`, direction 1 = output; GPIOE is bit 4 (`0x10`) and GPIOH (`0x80`) the LED, so `set_led` writes the direction `0x80` and keeps GPIOE an input. The pin has no interrupt, so it is polled, and no internal pull-up or pull-down (FTDI AN_184: tri-state), so an unwired input floats: that is why `io.read_input_c` is off by default. A report shorter than 5 bytes is a `Protocol` error, never a low level.
- 2026-11-24. The Linux driver `hid_ft260` registers an I²C adapter, creates no hidraw node and has no GPIO support, so with the i2c-dev backend `header_p7` is `None` and input C is `unsupported` (the outputs work). Reading it means unloading the driver (`sudo modprobe -r hid_ft260`), blacklisting it and reconnecting the bridge, so that hidraw exists (docs/linux.md).
- 2026-11-24. The Sensor Module's switches (VDD_EN on P3, the pull-ups on P4 to P7) are P-MOSFETs: a pin is on when it is LOW, and everything off is the output register `0xFF`, not `0x00`. The app writes the configuration register `0x02` (only P1 an input); power-up leaves `0xFF` there, which is how a module that lost its power or was replaced shows. Terminal 4 is GND as delivered (R20 = 0 Ω) and C only after R20 is out and R21 fitted, so C floats on an unmodified module.
- 2026-11-24. The revision test relies on R22 (10 kΩ) joining P0 and P1 on an R1.1: drive P0 low, then high, and read P1. P1 must be an INPUT then, since an output pin reads back its own level. The first draft of the detection wrote the configuration `0x00` first, and an R1.1 could never have been recognised (found when the test was written, fixed with the user: `0x02` is written before the test). The test also runs on a module that is taken over.
- 2026-11-24. A bus wrapper that delegates `I2cBus` by hand (`SimulatedBridge`, the tests' `Unpluggable`, `StuckSwitch` and the like) does not inherit a new default trait method: without an explicit `header_p7` input C reads `unsupported` and the simulated button never works. Also, with `MockClock` the polling of input C in `wait` is never due (`wait` runs on `Instant`, the job on the frozen clock): tests of input C need `SystemClock`.
- 2026-11-24. The MQTT burst handling used to keep the last command and drop the rest, right for the relay (a switch takes 300 ms) and wrong for the outputs, whose `set` topics name different outputs. `coalesce` keeps the last relay command and merges the Sensor Module's changes per channel, field by field, a later one overriding an earlier one for the same output.
- 2026-11-24. `cargo test -p tower-bridge-core api` runs 0 tests and exits green without `--all-features`: the `api` and `mqtt` modules sit behind features, and the default features are empty. Always test with `--all-features`, as CI does.
- 2026-11-24. Only a fatal bus error (`BusError::is_fatal`) may end a connection. `SensorModule::check` returns a non-fatal error for a failed I²C switch select (that is the bus, not the module, so not `Gone`), and `check_io` and `poll_io` pass on only the fatal ones.
- 2026-11-24. A relay command drains the command queue into `deferred` (`latest_relay_command`), so `measure_idle` serves the Sensor Module's commands from `deferred` too, or they would wait for the end of the measurement cycle.
- 2026-11-25. A bare `bool` positional in a clap derive is a flag (`SetTrue`) and panics in debug builds ("positional and it must take a value"); `io vdd <true|false>` needs `#[arg(action = ArgAction::Set, value_parser = clap::value_parser!(bool))]`. A test run found it; `cargo build` did not.
- 2026-11-27. The once-a-minute check of the Sensor Module reads the configuration register twice before it acts: one corrupted read would have switched VDD and both pull-ups off (a module that lost its configuration is set up again, everything off), and one failed read would have dropped the module and cleared its MQTT topics for a minute.
