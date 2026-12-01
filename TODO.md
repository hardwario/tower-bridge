# TODO

Work in progress and open items, kept current so anyone (person or agent) can pick up where the last session stopped. Update this file whenever you start, finish or defer a task. Move finished items to CHANGELOG.md, not here. Architecture and rules are in AGENTS.md.

## In progress

**Code improvements** (branch `matej/code-improvements`, from `matej/issue-2-sensor-series`, 1.2.0 unreleased; nothing pushed yet). Eight small changes from the review, one local commit each, in this order:

- Done: the access token goes only to an API server the instance has marked as its own.
- Done in code: the dashboard's Tauri capability is only `core:event:allow-listen` and `allow-unlisten`; the app builds with it and a test keeps it in step with the frontend's imports. **Not yet seen on a running dashboard**: start `TOWER_BRIDGE_DATA_DIR=<empty folder> ./target/debug/tower-bridge --simulate` (build: `npm run build && cargo build -p tower-bridge --features tauri/custom-protocol`), check that the cards show values (not "Cannot connect to the app backend"), that they change within 20 seconds and that Data and back works; if a call is refused, add its permission to `src-tauri/capabilities/default.json`. Also try how to open the web inspector in a debug build and write it into AGENTS.md.
- Done in files, not run on GitHub: the Cross images pinned by digest, a 32-bit ARM CLI (`armv7-unknown-linux-gnueabihf`) with a QEMU smoke test in the Cross and Release workflows, and a `linux-files` job that checks the nine Linux release files in a dry run. The two items about digests and the release dry run in the lists below stay until the workflows have run (push, pull request, `gh workflow run cross.yml` and `release.yml` on this branch).
- Done: the retained MQTT topics of a sensor, relay or GPS Module that left while the app was off are cleared after the start (`mqtt-topics.json`). Checked against a private mosquitto with the simulated bridge: the ten channel 1 sensor topics went and every other topic stayed, a moved relay and GPS Module cleared their old channel's topics. Not seen: a relay or GPS Module that is simply absent after a restart (the simulated bridge always has both; only unit tests cover it, and the minute before a missing GPS Module is taken as absent), nor on real hardware.
- Done: the XLSX export has a **Time (UTC)** column after the time column (checked with `TZ=Europe/Prague` across 2026-10-25: the local column repeats 02:xx, the UTC one runs 00:xx to 01:xx; the CSV shows `+02:00`, then `+01:00`). The spring change (a local clock that jumps) was not exported by hand.
- Done in code: Linux Open at Login quotes the `Exec=` line (`src-tauri/src/autostart/linux.rs`); `cargo test -p tower-bridge -- --ignored glib_reads` has GLib read back six odd folder names. **Not yet seen at a real login**: put an AppImage (from the `linux` artifact of a Release dry run) in a folder with a space, turn on Open at Login, check `Exec="..." --autostart` in `~/.config/autostart/TOWER Bridge.desktop` and `desktop-file-validate` on it, log out and in, look for the tray icon and `pgrep -af tower-bridge`. It runs as a normal instance on the real data folder (1.2.0 may migrate the database): back up `~/.local/share/com.hardwario.tower-bridge` first, or use a test user. Turn the option off afterwards. A path with a percent sign does not start under GLib whatever the line says.
- Done in code: writing a URL to an empty NFC Tag formats it (`nfc.rs`; the simulated NTAG in `bus/mock.rs` plays block 0 as the datasheet says, with a trace of what was written). **Not yet tried on a real tag**: needs the spare tag, with the phone out of reach and the user's own app closed. The steps (a read of block 0 first, clearing the capability container with a byte-by-byte confirmed `toolbox i2c-write`, then `nfc write hardwario.com/tower` and a check that block 0 reads as before except bytes 12 to 15, the address still 0x08, a power cycle of the bridge, a phone opening the URL) are in the plan; docs/hardware.md gets "Checked on real hardware" afterwards. Unverified from a primary source: what the chip does with a written byte 1 to 9 (so they are written back as read), and whether a new address applies at once or after power-up (the app never changes it).
- Waits for the user: the dashboard check of the narrowed capability, the push and pull request (CI, the Cross and Release workflows), the spare NFC Tag, the Windows machine.

**GitHub issue #2: every sensor its own series; R1 or tags; address collisions** (Freelo task 33962636, asked for on 2026-11-23). Decided with the user: the channel's MQTT topic stays and every sensor also gets `{prefix}/{metric}/{channel}/{sensor}`; sensors are named by part and address (`sht20-40`); a Climate Module R1 needs all four parts, with a setting per channel for four tags. Done on branch `matej/issue-2-sensor-series` (version 1.2.0, unreleased). Checked on real hardware on 2026-11-23 (Linux, the bridge through the kernel's i2c-dev): the test setup of 2026-11-16 (Climate Module R2.1 with a Humidity Tag R3 and a Temperature Tag on channel 0, Lux Meter and Barometer Tag on channel 1) shows every sensor with its name on the Dashboard, in the log, `status`, MQTT, REST, Prometheus, the CSV export and alerts; a tag unplugged and back; a Humidity and Temperature Tag without a Climate Module are two tags (1.1.1 called them a Climate Module R1); a Climate Module R2 with a Lux Meter Tag (0x44) and with a Barometer Tag (0x60) on one channel were reported after four minutes; the clean setup stayed quiet for the eleven minutes watched, but warned five times in the hour after (see the first item). Still open:

- From 2026-11-25: `cargo update -p cookie --precise 0.18.3`, `npm run notices`, and drop RUSTSEC-2026-0594 from `.cargo/audit.toml` (the fix was a day old on 2026-11-24, and updates skip versions younger than two days; the advisory does not apply to this build).
- The collision detector was rewritten on 2026-11-24 after the review (a score over the changed readings instead of a count in a window, which warned about lone sensors; see AGENTS.md). It was checked against the readings recorded on 2026-11-23 and with simulated months, not on the hardware: repeat the two collisions (Climate Module R2 with a Lux Meter Tag, then with a Barometer Tag, on one channel at a 2 s interval; a warning is expected after five to six minutes) and leave the correct set-up running for a day without a warning.
- All four tags on one channel (a Tag Module has three positions per bus): only the unit test covers the R1 name and the setting.
- A real Climate Module R1 (its name, and collisions with a Humidity Tag at 0x40 and a Temperature Tag at 0x48), and a Humidity Tag R4 (SHT30 at 0x44): none at hand.
- The migration on a copy of a real database (the counts of `readings` before and after).
- `docs/api.md` says `device` is always `ft260`; through i2c-dev it is the bus path (`0000:04:00.4`). Older than this change.
- Not done: the CLI dashboard lists further sensors under their row but draws only the channels' lines in its chart; manual screenshots with several sensors (`npm run manual:screenshots`).

**Fourth review and dependency updates** (asked for on 2026-11-10, done overnight without the user; merged from pull request #1 with CI, Cross and Audit green on all platforms, tagged v1.1.1 on 2026-11-10; the draft release waits for docs/release.md steps 3 to 5: approve the signing jobs, check and publish the draft, submit the Windows exes to AVG and Avast). Dependencies: `cargo update` (Tauri 2.12.5, tokio 1.54, rustls-webpki 0.103.16 for RUSTSEC-2026-0382), rusqlite 0.41 (bundled SQLite 3.54, for RUSTSEC-2026-0459), rust_xlsxwriter 0.102, npm patch and minor updates (marked 18.1.3, vite 8.3.6, vitest 5.1, playwright-core 1.65; versions published in the last two days skipped). Kept back: parking_lot 0.13 (crossterm and Tauri still use 0.12, so it would be in the tree twice), TypeScript 7 (svelte-check 4.7.8 still wants TypeScript 5 or 6), softprops/action-gh-release 3.0.4 (five days old, dependencies only). Seven parallel reviews (hardware, storage and MQTT, API security, service and CLI, Tauri shell, frontend, CI and release) found 39 issues; 33 are fixed, with tests where the code allows (see the CHANGELOG's 1.1.1 entry), one was already documented (the README asks for Safari 16.2 on macOS 11), and the rest are below. The version is 1.1.1 (unreleased). Checked: every command of the checklist in AGENTS.md, a simulated `run` against a local mosquitto (the relay's switch-back reaches the broker at a stop), a simulated app stopped by SIGTERM during a pulse (switched back, log complete), the palette and theme keys in Chrome. A final independent review of the whole diff found two regressions in these fixes (a failed switch-back retried at once instead of every second; an NFC write with a space reported as failed) and two gaps (a hung app ignored `kill`; the response header cap skipped lines without a colon), all fixed and tested.

Waiting for the user:

- Done on 2026-11-10 with the user's go-ahead (`gh api`): the `signing` environment requires the releaser's approval (self-review allowed, no admin bypass); the ruleset "Release tags" lets only admins create, move or delete `v*` tags; the ruleset "main" forbids force pushes and deletion; the default workflow token is read-only, Actions cannot approve pull requests, SHA pinning is required. Still open: 22 accounts have write access (5 admins, who can change these settings); fewer admins is an organization decision. The next release is the first with the approval step (docs/release.md, step 3).
- Dependabot for the GitHub Actions pins (`.github/dependabot.yml`, ecosystem `github-actions`) would keep the SHAs current; not added, since it opens pull requests.

Open from the review (not fixed):

- Pin the `cross` images by digest in Cross.toml (`image = "ghcr.io/cross-rs/<target>@sha256:..."`); the tag `0.2.5` can be moved. Try it in the Cross workflow first: unknown whether cross 0.2.5 takes a digest together with `pre-build`.
- The server mark that lets the CLI send the token (1.2.0) does not rule out that, on Windows with *Allow network access*, another user binds `127.0.0.1:<port>` beside our `0.0.0.0:<port>` and is reached first; not checked. That `try_lock_shared` reports a held exclusive lock on Windows is checked only by CI on `windows-latest`.
- MCP over HTTP: batches are accepted under every protocol version, and an unknown `MCP-Protocol-Version` header is not answered with 400. Left lenient on purpose: a strict answer could break a client that sends its own newer version with `initialize`.
- Requests without a token may name `*.localhost` in `Host` (not in `Origin`); browsers and macOS resolve such names to loopback themselves, so DNS rebinding cannot use them.
- The Data page keeps the previous table while a custom date is incomplete (exports are disabled); a hint would need a text in five languages.
- Needs real hardware: the HDC2080 check reads register 0xFC at 0x40 before the SHT20 soft reset (as `i2c-identify` already does on real tags); the GPS CFG-PRT resend; a pulse across a sleep. Needs Windows: the termination handler in the GUI app (no console).

**Update notices** (asked for on 2026-10-23). In-app installs were weighed and dropped (see AGENTS.md); the user chose notices. Decided with the user: the daily check is on by default (`check_for_updates`); a newer version shows as the tray item "Update Available: 1.0.2…", a Dashboard banner and one notification per version; Settings, About shows the last check, **Check now** and the switch.

Done and released as 1.1.0 (published 2026-10-23; the AVG and Avast submissions of its Windows exes, release.md step 5, still wait for a person): `src-tauri/src/update.rs` (GitHub API through ureq with the app's rustls), the tray item, the banner (closed per version), About, texts in five languages, the manual's Updates chapter in five languages, README, release.md, CHANGELOG. Checked: unit tests, the real request to GitHub (`cargo test -p tower-bridge -- --ignored asks_github`), a simulated app against a local file (found 1.0.2 after a minute, `update-notified.txt` written; a 404 logged once, no busy loop), the UI smoke test in Chrome and WebKit. Not seen yet:

- The tray item and the notification on a real desktop (macOS needs a signed bundle for notifications; Windows; Linux), and **Check now** in the real app. 1.1.1 is the first release after 1.1.0: once it is published, a running 1.1.0 should offer it within a day (or at once with **Check now**).

**tower-bridge-cli as the headless sibling of the desktop app** (asked for on 2026-10-18). Decided with the user:

- Scope: everyday commands plus `run`, a service without a window (history, alerts, MQTT, REST, MCP), and a terminal dashboard (ratatui), the default of a bare `tower-bridge-cli` in a terminal.
- Name stays `tower-bridge-cli`; settings, database and data folder are shared with the app; the bring-up commands move under `toolbox`.
- Commands: `dashboard`, `run`, `status`, `watch`, `relay` (`true`, `false`, `pulse [--ms]`), `gps`, `nfc` (`nfc write <url>`), `identify`, `rescan`, `export` (`--from --to` or `--last 7d`), `alerts`, `config` (`show`, `get`, `set`), `mcp`, `toolbox`. Global `--data-dir`, `--simulate`, `--json`, `--color`. Exit codes 0 ok, 1 error, 2 usage, 3 bridge busy, 4 not found.
- The REST API gains `GET`/`PUT /api/v1/nfc` and `nfc` and `mqtt` in `/api/v1/status`; MCP shows the NFC Tag in `get_device_status`.

Steps:

1. Done: `crates/tower-bridge-service`, the app's hub, settings, paths, state, control and API backend, shared by the app and the CLI; an instance lock per data folder.
2. Done: `Mode::Session` for short CLI commands (nothing recorded, published or served; settings only read).
3. Done: NFC and MQTT in the API (`GET`/`PUT /api/v1/nfc`, `nfc` and `mqtt` in the status, OpenAPI, api.md). MCP shows the NFC Tag in `get_device_status`, next to the relay and GPS, instead of a separate `read_nfc` tool.
4. Done: the CLI in modules (`access.rs` decides between a running instance and the bridge; `remote.rs` is the API client); text or NDJSON output; exit codes. Checked against a simulated desktop app holding the bridge.
5. Done: the terminal dashboard (`tui/`), checked in a pseudo-terminal.
6. Done: tests (unit, TestBackend renders, assert_cmd contract against the simulated bridge); docs/cli.md (with systemd and launchd examples), README, CHANGELOG, AGENTS, a "Command line" chapter and a troubleshooting entry in all five manuals; release archives of the CLI in release.yml (Linux x86_64 and aarch64 through `cross` with a glibc 2.28 floor, macOS universal, Windows with the static CRT check), a `workflow_dispatch` dry run, and the third-party notices covering the CLI.

Committed (3636cdc). A second review the same day found about 40 issues, fixed after it (see the 2026-10-18 learnings in AGENTS.md). Still open:

- The CLI's Linux builds in the `cross` images (Ubuntu 16.04) work: the Cross workflow built x86_64 and aarch64 (and macOS Intel) on GitHub on 2026-10-19, aws-lc included. The release workflow's own CLI jobs and its dry run have not run yet.
- A 32-bit Raspberry Pi build (`armv7-unknown-linux-gnueabihf`) is not in the matrix yet.
- Tried on real hardware on 2026-10-19 (macOS; Temperature Tag, CO2 Module, VOC-LP Tag, Relay Module, GPS Module, NFC Tag on channel 0; Humidity, Lux Meter and Barometer Tags on channel 1): every toolbox tool, the session commands, `run` with REST, MCP (HTTP and stdio) and MQTT against a local mosquitto, remote commands through it, the dashboard in a pseudo-terminal, Ctrl+C and SIGTERM, and a pulse switched back when `run` stops. Fixed after it: the GPS Module shows as soon as the receiver acknowledges its setup (its first report took up to 2 minutes), `toolbox voc` reports the preheat (up to 5 minutes; 90 s on this tag) and counts only values, `toolbox gps` prints text, `toolbox i2c-identify` names the modules' expanders, UART bridge, SGPC3 and receiver, `config get <group>` masks secrets, no "gone" log lines when the service stops. Not covered: a GPS fix (indoors), unplugging the bridge while the CLI runs.
- The release dry run (`workflow_dispatch`, Actions, Release, Run workflow) has not been tried yet; `release.yml` is on `main` since 2026-10-19.
- The Linux AppImage bundles LGPL libraries (WebKitGTK, GTK, GLib); the notices name them and point to the Ubuntu sources. Have someone check that this is enough for LGPL.

Published on 2026-10-19 as the public repository https://github.com/hardwario/tower-bridge; `main` is the only branch.

## Overnight review, 2026-10-18 (committed)

Five reviews (Rust core, security, docs and translations, UI, release) found about 80 issues. Fixed:

- **Acquisition:** unplugging with a VOC-LP Tag or GPS Module attached no longer spins the thread at 100 % CPU without reconnecting; a bridge with only a CO2 Module or VOC-LP Tag no longer reconnects forever during warm-up; a VOC-LP Tag dropped between cycles leaves the sources; CO2 and VOC modules survive Rescan and re-detection (no new 60 s charge, no lost SGPC3 baseline); a stale barometer no longer compensates the LP8; the LP8 state file is deleted after a fault; another device at 0x21 no longer hides a GPS Module on the other channel, and only the four connected expander pins are driven until the receiver answers. Regression tests for each, with simulated LP8, SGPC3 and u-blox devices in `bus/mock.rs`.
- **Relay:** a burst of queued commands switches once (the last wins) and answers every caller.
- **MQTT:** a prefix change or stop sends every clear and `offline` before disconnecting; TLS with an unreadable system certificate no longer kills the hub thread (which now also restarts after a panic); topics and alerts of a sensor that left a channel are cleared per metric; the GPS topics of an old channel too.
- **Alerts:** editing a rule no longer fires an active alert again.
- **API:** at most 64 connections, idle ones closed after 30 s; tokenless access only from http(s) pages on localhost (no more `tauri://` or `*.localhost`); MCP batches of at most 32 calls, with header checks; the CSV export is streamed; MCP texts mention CO₂, VOC and GPS, and no longer the meaningless serial number; the OpenAPI document lists every route and error.
- **Storage and settings:** retention really shrinks the database; the data range query uses the index; a damaged database is moved aside and replaced; settings are flushed to disk and readable by the user only; the `--mcp-stdio` bridge reads the settings without ever moving the file; development instances never take over Open at Login.
- **Startup:** a fatal error shows a message box instead of crashing silently.
- **NFC:** an interrupted write leaves an empty tag, never a mix of two URLs.
- **Tray:** the menu lists a line per measured metric (CO₂ and VOC included), none without a bridge. Not yet seen on a real tray.
- **Notifications:** the channel in titles is translated.
- **UI:** the colour picker no longer gets clipped; legends show the unit once, so names fit; the sidebar scrolls in small windows; the manual is one column below 1000 px; the big readings keep their decimal point; light-theme contrast; the chart tooltip only in the hovered chart, with labelled min and max; the GPS card keeps its size while searching; the Data table keeps its time column; aligned alert fields; recent alerts wrap cleanly; neutral hover; one Tab stop per segmented control; the drag handle is no dead Tab stop; selects drawn the same everywhere; the Bridge card lost its empty gap; the Linux permission banner gives a command that works with the AppImage; the NFC card confirms a write; the manual's image viewer has a close button; a missing value is a muted placeholder.
- **Docs and translations:** README, api.md, mqtt.md, hardware.md, the manual (dashboard cards, translations in all languages) and the CHANGELOG (rewritten as one list for the first release); about 60 translation fixes from a native-level review (Czech, Slovak, German, Polish).
- **Release:** CI tests the whole workspace on all three OSes with read-only permissions; the release runs the tests first and creates the draft once; `check-version` covers the workspace and the CHANGELOG.
- **Checked in an isolated `--simulate` instance of the built app** (the simulated bridge now has every module): CO₂, VOC and a GPS fix over REST and Prometheus, no warnings in the log, and 20 concurrent relay requests all answered at once.

A final independent review of the night's diff found one regression, fixed with a test: a stuck I²C switch counted as "no value yet" and was never recovered. Also fixed from it: MQTT reconnects after a hub restart; switching a rule off ends its alert at once; no tray lines without a bridge; a non-blocking fatal message on Linux; a CSV export failing midway is reported; the damaged database keeps its write-ahead log; the Rescan result sits beside the buttons; the interval dropdown text is centred; narrow manuals mark the chapter being read.

### Asked for on the morning of 2026-10-18 (done)

- The map no longer draws bands across the north when zoomed out: outlines crossing the 180th meridian (Russia, Fiji, Antarctica) are continued across it.
- Card titles "NFC" and "Relay" (translated); the GPS card before the NFC card, also in saved layouts; tags are named "TOWER … Tag"; the ⓘ data sources show full product names (TOWER Barometer Tag), and the GPS card has one too.
- The sidebar lists the modules A to Z, without the relay state.
- "API server port" instead of "Port".
- The Dashboard shows only connected modules; stored lines of unplugged ones were "Kanál 0" and are now on the Data page as "… (disconnected)".
- The relay card says "State:" before its dot; the Bridge Module card sorts the modules A to Z within each channel; the move and zoom hint sits right above the first chart; the ⓘ reads "I²C (chip FT260) → channel 0 → address 0x48 (chip TMP112)" in normal type and opens to the side with room.
- The sidebar collapses to an icon rail ("‹ Collapse" at its bottom); the Data table fills the window; the manual lists the sensor tags as a sublist; the map stops at the poles.
- The tray shows no "Updated" line while readings are fresh, only a status line when something is wrong or the readings are overdue (two intervals and a minute). A connected sensor without a value yet shows a spinner instead of "-".

### Decided by the user (2026-10-18), to do next

- Done: the JSON durations are integer milliseconds, `cooldown_ms` (alert rules), `sample_interval_ms` (settings, status, MCP), MCP `repeat_after_ms`; settings version 6 converts older files.
- Done: alert limits on charts are a light red band over the values beyond the limit, with a faint line at the limit, instead of dashed lines.
- Done: third-party notices (`THIRD-PARTY-NOTICES.md`, `npm run notices`) for every crate, bundled npm package, font, icon set and map source, opened from the Manual's About chapter ("Third-party notices"); CI checks that they are current.
- Done: workflow actions pinned to commit SHAs, moved to their Node 24 majors (Node 20 is past end of life); the release checks that the Windows exe imports no C runtime DLL. Not yet run on GitHub.
- Done: an hourly summary table (`readings_hourly`, schema migration 4) for chart buckets of an hour or more; checked against a copy of the real database (migration 9 ms, identical buckets).
- Kept as they are: the brand red for switched-on toggles; the word "I²C channel" (not "bus").

## Open questions from the review

- The acquisition loop's reopen after five failed cycles has no test, because the loop waits in real time. A clock-driven wait would make it testable.
- The Identify blink (about 0.75 s) still delays relay commands. Low priority: fixing it means timing the LED toggles in the wait loop like a pulse, for a rare case.

## Deferred (the user decided to postpone)

- Splitting `acquisition.rs` and `climate.rs` into smaller modules (from the code improvement review; postponed on 2026-11-28). Every open branch rewrites both files (pull request #3 adds 1310 and removes 296 lines of `climate.rs`, #4 416 and 50, #5 510 and 29 plus 79 in `acquisition.rs`, #6 947 and 18 in `acquisition.rs`, and the LCD Module branch 355 and 27), and git does not follow code moved into new files, so each branch would have to be applied again by hand. Do it after they are merged. The tests `steady_state_sequence_matches_drivers` and `slow_sensor_waits_are_lent_out_and_the_channel_restored` (in `climate.rs`) guard the measurement cycle while it is split.

- More visuals for the README: photos of a real setup (a bridge with modules on both channels), of the VOC-LP Tag and the NFC Tag (the docs site has none), and a screenshot of the tray menu. Not wanted for now (the user, 2026-10-20).

- Let the user name the channels (for example "Indoors" or "Outdoors") and show those names in the panels, legends, notifications and MCP output instead of the module names. Deferred on 2026-10-17.

- A built-in MQTT broker again, for users without one (removed on 2026-10-17: rumqttd was barely maintained and could not be stopped without a restart). Options when it comes back: a maintained embeddable broker, or bundling Mosquitto. Deferred on 2026-10-17.

## 1.0.1

- Published on 2026-10-19 (https://github.com/hardwario/tower-bridge/releases/tag/v1.0.1), the first release the workflow built without hand repairs. Tested by the user from the draft: the notification permission prompt at the first start, **Send test** shows a banner and a click opens the dashboard, Open at Login appears as TOWER Bridge under Open at Login. Not yet seen on macOS 11 or 12 (launch agent kept there) or with notifications turned off on a real install.

- Windows, 2026-10-20: the user's test of v1.0.1 went well, but AVG's CyberCapture held the exe at its first start for analysis. The signing is correct (see AGENTS.md). Done: step 5 of docs/release.md (submit each release's exes to AVG and Avast); a version resource for `tower-bridge-cli.exe` (`crates/tower-bridge-cli/build.rs`, "TOWER Bridge CLI"). The user submitted the v1.0.1 exes to AVG on 2026-10-20 (Avast shares its engine; its form is optional). Open: check the CLI exe's Details tab in the next release; the next CHANGELOG entry mentions the CLI's version information (CI wants the newest heading to match the version, so it waits for the version bump).

## Before the first release

- CI is green on GitHub since 2026-10-19 (the first run failed only on a constant that is dead code on Windows).
- v1.0.0 was published on 2026-10-19 (https://github.com/hardwario/tower-bridge/releases/tag/v1.0.0) with all 15 files: the Windows and macOS signing worked on GitHub (the Windows job after the OIDC subject fix, see AGENTS.md). Two files were repaired by hand in the draft: the Linux CLI archives (left out by an artifact-name bug) were uploaded from the run's artifacts, and the macOS CLI archive was repacked with the executable bit; the workflow is fixed for the next release. Everything the signing needs exists: the GitHub environment `signing` (tags `v*`, no required reviewer) with its variables and secrets, and on Azure the app `github-codesign` (client ID 33ad3a9c-0938-406a-816b-4937325ac58c) with the GitHub OIDC trust (subject `repo:hardwario@28539912/tower-bridge@1425884115:environment:signing`) and the role Artifact Signing Certificate Profile Signer on the `hardwario` profile only.
- macOS signing and notarization (the `sign-macos` job, written on 2026-10-19, see docs/release.md): the Developer ID Application certificate "HARDWARIO a.s. (C32QFQ68V9)" was created on 2026-10-19 by the Account Holder from a key generated here (the API answers 403 to anyone else) and is **valid until 2027-11-18: renew it before then** (a new certificate request, uploaded by the Account Holder, then a new `.p12` in the secrets). The 2021 certificates (HARDWARIO s.r.o.) expired on 2026-08-30. The API key W6NY8BG8Q4 (shared with the mobile app builds on Codemagic) notarizes. The `signing` environment holds the secrets `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` and `APPLE_API_KEY_P8` and the variables `APPLE_API_KEY` and `APPLE_API_ISSUER` (since 2026-10-19). The job ran on GitHub for v1.0.0: app, dmg and CLI accepted by Apple, `spctl` reports Notarized Developer ID.
- macOS with the theme set to System and the Mac in dark mode: the dashboard's title bar stays light while the page is dark (seen 2026-10-19 on the debug build with a fresh data folder; tao leaves the app appearance alone when no theme is given, and the binary declares SDK 27). Light and Dark themes are fine.
- Panels can be reordered with the pointer only; arrow-key reordering would make it keyboard accessible.

## Waiting for hardware

- The tray menu's metric lines are added and removed at run time (`Menu::insert`, `remove`); check them on a macOS menu bar, a Windows tray and a Linux AppIndicator.

- Windows and Linux builds have not been tested on real hardware.
- Climate Module R2 (SHT30) has not been tested on real hardware.
