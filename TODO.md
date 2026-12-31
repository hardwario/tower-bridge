# TODO

Work in progress and open items, kept current so anyone (person or agent) can pick up where the last session stopped. Update this file whenever you start, finish or defer a task. Move finished items to CHANGELOG.md, not here. Architecture and rules are in AGENTS.md.

## In progress

**Release 1.3.2: dependency updates and sixth review** (asked for on 2026-12-31: "update components, review code, release new version"; branch `deps-review-2026-12-31`).

- Dependencies published before 2026-12-29 15:00 UTC (two days): Cargo's whole tree (zbus 5.19.2 and 6.10.0 and zvariant 5.15.2 for RUSTSEC-2026-0724, -0740 and -0741, which failed the scheduled Audit on 2026-12-28; tokio 1.55.1, rust_xlsxwriter 0.107, mdns-sd 0.23.1, ureq 3.6.1), npm (Svelte 5.63.0, Vite 8.4.6, svelte-check 4.8.2, marked 18.4.5, playwright-core 1.66.1), Actions (azure/login 3.1.1, action-gh-release 3.1.1), cargo-audit 0.23.0.
- Kept back: TypeScript 7 (see AGENTS.md, 2026-10-17), and as too new Svelte 5.63.1 and 5.64.0, zbus 6.11, wry 0.58.3, tao 0.38.1 and rust_xlsxwriter 0.108: take them next.
- Four parallel reviews (hardware; storage, service and app; API, MQTT and remote bridge; frontend and CLI) found 31 issues; all but the first one under Open are fixed (the CHANGELOG's 1.3.2 entry), with tests where the code allows.

Not tried on hardware: every relay fix (a bad contact during a pulse, a stop during a measurement), CO₂ and VOC values after a sleep. Not tried on Windows: the export over a file open in Excel, commands next to `run` with a remote bridge selected. Not tried on macOS: Open at Login switched off in System Settings.

Open:

- The phone dashboard reads the temperature unit only when it connects.
- Changing the MQTT prefix while the broker is away leaves the old prefix's retained topics there (they are cleared only over a live connection, and the new prefix's list replaces the old one).
- Svelte 5.63 deprecates the `class:` directive and `{@const}`: 51 warnings in `npm run check`, no errors. Migrate in a change of its own.

**Dashboard link between versions, 1.3.1** (asked for on 2026-12-24; merged from pull request #68 with CI green on all platforms, tagged v1.3.1 on 2026-12-24, built, signed and notarized after the user's approval of the `signing` environment, published at the user's request on 2026-12-24 with `gh release edit --tag` (https://github.com/hardwario/tower-bridge/releases/tag/v1.3.1), the latest release; all 21 files, the 10 checksums match GitHub's digests, and `asks_github` reads it. Open: submit its two Windows exes to AVG and Avast, docs/release.md step 5). `nfc write-dashboard` of the CLI 1.2.0 to 1.2.2 was refused by 1.3.0 even without `--channel`; `--metrics` and `--no-token` of 1.3.0 were silently ignored by a running 1.2.x, so the tag got the token anyway (also from the desktop app following such a remote bridge). Checked with the released macOS binaries of 1.2.0, 1.2.2 and 1.3.0 against a simulated instance; every other everyday command works between 1.2.2 and 1.3.0 in both directions. The user tried 1.3.1 on 2026-12-27 and it works; which parts is not recorded, so the dashboard link on a real NFC Tag stays open here, as do the two points under 1.3.0 below.

**Release 1.3.0: numbered MQTT topics, fifth review** (asked for on 2026-12-24; merged from pull request #67 with CI green on all platforms, tagged v1.3.0 on 2026-12-24, built, signed and notarized after the user's approval of the `signing` environment, published at the user's request on 2026-12-24 with `gh release edit --tag` (https://github.com/hardwario/tower-bridge/releases/tag/v1.3.0); all 21 files, the 10 checksums match GitHub's digests; 1.3.1 followed the same day). Everything on `main` since 1.2.2 (#61, #62, #64, #65) and:

- A further sensor's MQTT topic ends in a number (`tower/humidity/0/1`), as the user decided on 2026-12-04 and again on 2026-12-24, instead of the sensor ID of 1.2.0 to 1.2.2; the old retained topics are cleared at the first start. Checked against a local mosquitto with the simulated bridge: the old topics go, a number moves to the next sensor when a Temperature Tag drops out.
- With an MPL3115A2 on both I²C channels (a Climate Module on one, a Barometer Tag on the other) the address check's bursts kept the acquisition thread busy, at the start and every 10 minutes: relay commands, API calls and the shutdown waited until they ended (`Worker::wait`; only on `main` since #65, never in a release).
- A remote bridge of a newer version that reports a module this version does not know (`modules`, new in #61), or an alert of a metric it does not know, broke the whole connection: such entries are now skipped, as the sources already were (`model::known_entries`).

Not tried on hardware: the numbered topics, the bursts with an MPL3115A2 on both channels.

**LCD Module and Sensor Module, not supported** (issue #47): both are found by reads only and listed as not supported on the TOWER Bridge Module card, in the sidebar, in `tower-bridge-cli status` and in `modules` of the API and MCP. The user tried it on 2026-12-15 with an LCD Module and a Sensor Module on channel 0 and no sensors: the card, the sidebar, `status` and `--json` list both as not supported, neither module changes, an unplugged LCD Module goes within a minute and Rescan finds it again. Not tried: a long run, a module on channel 1.

**False 71.7 °C from the Humidity Tag, 1.2.2** (asked for on 2026-12-15; merged from pull request #57 with CI green on all platforms, tagged v1.2.2 on 2026-12-15, built, signed and notarized after the approval of the `signing` environment, published at the user's request on 2026-12-15 with `gh release edit --tag` (https://github.com/hardwario/tower-bridge/releases/tag/v1.2.2); all 21 files, the 10 checksums match GitHub's digests, and `asks_github` reads it. Open: submit its two Windows exes to AVG and Avast, docs/release.md step 5). At 21:08:20 UTC the user's SHT20 (Humidity Tag next to a Temperature Tag, channel 0) read 71.69 °C once between 26.71 °C readings, in the cycle where the log shows `ft260: I2C transfer failed (timeout), resetting controller and retrying`; the alert triggered and recovered at once. Cause and fix in AGENTS.md (2026-12-15, plain reads). Done: the FT260 no longer repeats a plain read, the NFC block read repeats address and read, tests for both (the FT260 one returns 71.69 °C with the old code). At the user's request the bad sample and its two alert entries were deleted from the user's database on 2026-12-15, and that hour's summary recomputed (the app kept running; a backup was taken first). Not tried on hardware: how often the FT260 times out (once in this day's log).

**Tray menu: a line per sensor, 1.2.1** (asked for on 2026-12-15; merged from pull request #52 with CI green on all platforms, tagged v1.2.1 on 2026-12-15, built, signed and notarized after the approval of the `signing` environment, published by the user on 2026-12-15 (https://github.com/hardwario/tower-bridge/releases/tag/v1.2.1) with its tag, the latest release; all 21 files, the 10 checksums match GitHub's digests, and the app's real update check (`asks_github`) reads it). The menu showed "Temperature: 25.2 °C / Humidity Tag 0x40 25.4 °C"; now every sensor of a metric has its own line, "Temperature (Humidity Tag): 25.4 °C" below "Temperature: 25.2 °C", with no I²C address. The user checked the menu with the simulated bridge (every module, twelve lines). 1.2.0 was published by the user on 2026-12-15 with the tag `untagged-686232597f494e82064b` instead of `v1.2.0` (see AGENTS.md), so no app offered it; the 1.2.1 notes therefore list the changes of 1.2.0 too. Open: submit its two Windows exes to AVG and Avast (docs/release.md step 5); with the user's consent, point the 1.2.0 release back at `v1.2.0` and delete the stray tag.

**Remote bridge** (the desktop app follows `tower-bridge-cli run` on another computer through its REST API and live events). The charts, the Data page, the alert log and the exports read the other computer's history over the API too; that part is not yet tried on hardware.

The user tried it with a simulated Raspberry Pi: a Debian 12 virtual machine under QEMU with the TOWER Bridge Module passed through over USB, running `tower-bridge-cli run`, and the desktop app on the host following it. Not tried on a real Raspberry Pi, and not with a Relay Module, an NFC Tag or a GPS Module.

Open:

- A remote source whose command waits for an unreachable bridge stops only when that call ends (up to 20 s); its late events then reach the next source.
- A save sent at the moment the remote bridge first answers can send this computer's alert limits to it.
- Events from a remote bridge are not throttled: a faulty or hostile one can flood the app with readings and notifications.
- On a Raspberry Pi installed from the Debian package, the commands the banners name (`config get api.token`, `status`) must run as the service's user with `--data-dir /var/lib/tower-bridge`; say so in the manual when both changes are in.
- A stop that takes the source while the hub is switching it finds none, and the source the hub then starts runs until the process ends.
- With several remote bridges: `AGENTS.md` names `bridge.mode` and `Alerts.svelte` loses its condition on it; the manual's sentence that the history is not shown yet goes.
- An older remote bridge without `/api/v1/readings/range` gives its raw 404 message.
- `csv_rows` relies on the exact columns `write_csv` writes and does not check the header.
- The XLSX export reads a remote bridge's CSV rows without a limit on the line length.

**Found on the network** (mDNS `_tower-bridge._tcp`: the API server announces itself with `api.allow_lan`, and the app lists what it finds in the Bridge settings). Not tried on hardware yet: a real Raspberry Pi, the app on Linux, macOS and Windows (and their prompts for network access), Docker or a VPN on the desktop with the bridge in the LAN.

Open:

- With several remote bridges (#38): choosing a found bridge adds it as a new remote (done in the merge on `dev-hynek-host`).
- The announcement is on by default and publishes the host name and the version on every network interface.

**HTTPS for the API server and the remote bridge** (asked for on 2026-12-07). Done: HTTPS on the API server (`api.tls`: a self-signed certificate in the data folder; its fingerprint in Settings, API & MCP, in the log and in `status`; plain HTTP from the network gets 400 `https_required`) and the desktop app's remote bridge over HTTPS (`bridge.tls`, the fingerprint pasted in Settings, Bridge as `bridge.fingerprint`), with the manual's note on Tailscale and WireGuard. The user tried both on 2026-12-09 on Linux with a real bridge (Climate Module R2 on channel 0, Humidity Tag on channel 1): HTTPS and the 400 for plain HTTP, the same fingerprint in the log, `status` and openssl, a missing key file, a new certificate, a missing, pasted and wrong fingerprint, HTTPS switched off and on again, a server without HTTPS, the USB cable pulled while following.

Open:

- With several remote bridges (#38): `tls` and `fingerprint` are per remote (done in the merge on `dev-hynek-host`).
- The mDNS announcement carries no HTTPS flag, so a found bridge with HTTPS first shows the banner about HTTPS at one end only.
- History and exports from a remote bridge: a certificate error must not read "Bridge Module is not connected".
- The manual should say to replace the token after turning HTTPS on: it travelled unencrypted before.

**Several remote bridges** (Settings keeps named remote bridges in `bridge.remotes`; the menu at the top of the sidebar chooses the one followed, `bridge.selected`). Not tried on hardware yet.

**Humidity Tag, every chip** (branch `matej/humidity-tag-all-revisions`): a Humidity Tag with an HTS221, an HDC2080 or an SHT30 at 0x44 is measured, and the tag is named after its chip. So far everything was tested only on a Humidity Tag R3, since no other revision was available. Open question for the hardware team: which address does a manufactured R4 use (the rev 4.0 schematic gives 0x45, twr-sdk and the docs 0x44)? The HTS221 is read 100 ms after its trigger and then polled for up to 300 ms without the idle hook, since ST gives no conversion time; left so until an R1 can be measured (the user, 2026-12-04). The manual's screenshots still show the sidebar without the chip: regenerate them on a Mac, in a commit of their own.

**Dashboard for phones from the NFC Tag** (asked for on 2026-11-16). A phone held to the TOWER NFC Tag opens a live, read-only dashboard served by the API server. Done: the read-only token (`api.read_token`), which may only `GET` the live events, the readings and the alerts, with at most 6 of the 8 event streams; the page at `/` (`http://<address>:8180/#t=<read-only token>`; `/d` for older links); writing its link to the NFC Tag (NFC card, API, CLI); links that show only some values (`/?metrics=temperature,humidity`), and links without a token with the setting `api.public_dashboard` (branch `matej/dashboard-metrics`, not yet tried on a phone). The user tried it over HTTPS on one Android phone on 2026-12-15, where the certificate warning and the fingerprint check went as the manual describes.

Open:

- Still to try on an iPhone and a second Android phone (the user asked for at least one iPhone and two Android phones).

**Dependency updates and a calmer spinner, 1.1.2** (asked for on 2026-12-14; merged from pull request #40, the spinner committed on `main` after it, tagged v1.1.2 on 2026-12-14, built, signed and notarized after the approval of the `signing` environment, published by the user on 2026-12-14 (https://github.com/hardwario/tower-bridge/releases/tag/v1.1.2), the latest release; all 15 files, and the 7 checksums match GitHub's digests. Open: submit its two Windows exes to AVG and Avast, docs/release.md step 5). Versions published before 2026-12-12 (two days), resolved with `npm install --before` and nightly Cargo's `--publish-time` (see AGENTS.md):

- Cargo: Tauri 2.13.0 (gtk 0.19, webkit2gtk 3, wry 0.58, tao 0.38), rusqlite 0.44 (bundled SQLite 3.55), rust_xlsxwriter 0.105, rustls 0.23.49, tokio 1.54.2, ureq 3.6, serde_json 1.0.157 and the rest of the tree. The old tree had advisories now fixed: serde_json RUSTSEC-2026-0649, -0650 and -0659, url RUSTSEC-2026-0592, cookie RUSTSEC-2026-0594.
- npm: @tauri-apps/api and cli 2.13.0, Svelte 5.60.2, svelte-check 4.8.0, Vite 8.4.2, Vitest 5.1.2, marked 18.4.1, playwright-core 1.66.0 (WebKit 27.2; run `npx playwright-core install webkit` once), @sveltejs/vite-plugin-svelte 7.3.3, @types/node 26.6.12, @tsconfig/svelte 5.0.9.
- Actions: setup-node 7.2.0, action-gh-release 3.0.5, the current rust-toolchain `stable` commit.
- Node: CI and releases build with Node 26, the newest LTS (was 22); the minimum (`engines`, README, AGENTS.md) is 26 too, so it is the version CI tests. All checks ran on Node 26 locally.
- Code: the MQTT TLS setup names its crypto provider (rustls deprecated the old builder; new test `tls_config_builds`); the tray uses `icon_templated` and `set_icon_templated`; the macOS webview store id is set with `profile_identifier` (same store, so saved layouts stay; still macOS-only).
- Fix: a CI run failed in `pulse_switches_over_and_back` (a relay pulse ended up to 1 ms short since 1.1.1, by the wall clock in whole milliseconds; once in about 40 runs). The wall-clock end is now a `SystemTime`; 0 failures in 200 runs.
- Kept back: Tauri 2.13.1, tauri-build 2.8.1 and @tauri-apps/cli 2.13.1 (published 2026-12-12; fix a crash when a tray icon is dropped off the main thread and a deadlock in `get_focused_window`: take them next), Svelte 5.61.0, rust_xlsxwriter 0.106 and action-gh-release 3.0.6 (all 2026-12-13), TypeScript 7 (svelte-check 4.8 needs 7.1, still a release candidate), parking_lot 0.13 (crossterm 0.29 still uses 0.12). `cargo audit` lists chrono as unmaintained (RUSTSEC-2026-0543, a warning; a direct dependency, so replacing it would be a change of its own).
- Checked on macOS: every command of the checklist in AGENTS.md (253 Rust tests, UI smoke in Chrome and WebKit), `notices -- --check`, `check-version`, `cargo audit` and `npm audit` (no vulnerabilities), and a simulated debug app (dashboard renders, clean log, stops on SIGTERM). CI on pull request #40 passed on 2026-12-14 (app on macOS, Ubuntu 22.04 and Windows; core, service and CLI; frontend; the CLI in `cross` for Linux x86_64 and aarch64 and macOS Intel; advisories). Not checked yet: the tray icon on a real menu bar.

- Spinner (asked for on 2026-12-14, committed on `main` after pull request #40): the user found that the waiting spinner seemed to turn in its centre too. Frames in Chrome, WebKit and the system WebKit showed a rigid rotation, so it was an optical effect of the fast open arc; of five drafts the user chose a faint ring with a quarter arc turning once a second (`Icon.svelte`). The browser preview has `co2=warming` (CO2 and VOC cards waiting for their first values), with a smoke test case. Checked: `npm run check`, `npm test`, the UI smoke test in Chrome and WebKit, `npm run build`, and the waiting CO2 card in a simulated debug app. No manual screenshot shows a spinner.

Next: release step 5 above (a person, the forms need a reCAPTCHA).

**Dependency updates of 2026-12-15** (asked for on 2026-12-15; merged from pull request #44 on 2026-12-15 with CI and Cross green on all platforms): the newest stable versions, for 1.2.0. The user lifted the two-day rule for this update, so versions published on 2026-12-13 to 2026-12-15 are in.

- Cargo: Tauri 2.13.1, tauri-runtime-wry 2.14, tauri-build 2.8.1 and tauri-utils 2.11.1 (a crash when a tray icon is dropped off the main thread, a deadlock in `get_focused_window`; the Wry runtime now runs window and webview operations as closures on the main thread), rust_xlsxwriter 0.106 (fixes only), tracing 0.1.45, tracing-subscriber 0.3.24, aws-lc-rs 1.20 (aws-lc-sys 0.48), indexmap 2.15. The tree lost 15 crates (serde_with's optional jiff and schemars, softbuffer, fs_extra and others): 547 in the notices.
- npm: @tauri-apps/cli 2.13.1, Svelte 5.61.0, Vite 8.4.3, marked 18.4.2 (still pinned exactly; the five manuals, README, CHANGELOG and docs render to the same HTML as with 18.4.1).
- Actions: action-gh-release 3.0.6 (dependencies only); every other pin is the newest release.
- Kept back: TypeScript 7 (svelte-check 4.8 needs 7.1, still a release candidate), parking_lot 0.13 (crossterm 0.29 and tao 0.38 still use 0.12, so it would be in the tree twice). generic-array, matchit and target-lexicon are pinned by the crates that use them.
- Checked on macOS: every command of the checklist in AGENTS.md (272 Rust tests, UI smoke in Chrome and WebKit), `notices -- --check`, `check-version`, `cargo audit` and `npm audit` (no vulnerabilities; the same six unmaintained warnings), an XLSX export from the CLI, the relay buttons in the preview with Playwright (Chrome and WebKit), and a simulated debug app: the dashboard opens at the first start, Activate and Pulse switch the relay as labelled, the app keeps recording after the window is closed, and SIGTERM stops it cleanly. Not checked: opening the dashboard again from the tray (see AGENTS.md, 2026-12-15).

**CI runners: Ubuntu 22.04 is retired on 2027-04-17** (asked for on 2026-12-15, pull request #45: CI green, and a Release dry run on the branch passed every build, with the Linux CLI builds needing at most glibc 2.18; the logs show each job on the image intended). GitHub deprecated `ubuntu-22.04` on 2026-09-17; from 2027-04-17 jobs on it fail, and before that on 2027-03-23, 03-30, 04-06 and 04-13 from 14:00 to 24:00 UTC (actions/runner-images#14254). Done: the jobs where the image does not matter run on `ubuntu-24.04`: CI's core tests, the Cross workflow, and the release's test job and Linux CLI hosts (the CLI builds run in the `cross` images either way). Still on 22.04: the AppImage build in release.yml and CI's App job for Linux, which tests on the same image.

Decide before March 2027 (the user): build the AppImage on `ubuntu-24.04` (glibc 2.39: no longer runs on Ubuntu 22.04, Linux Mint 21 or Debian 12), or in an `ubuntu:22.04` container on a newer runner (keeps glibc 2.35; Node, Rust and the apt packages then go into the container). Not on 26.04 as things stand: glibc 2.43, and its runners install x86-64-v3 builds of the system packages (actions/runner-images#15409, open), which the AppImage would carry (see AGENTS.md, 2026-12-15).

**Fourth review and dependency updates** (asked for on 2026-11-10, done overnight without the user; merged from pull request #1 with CI, Cross and Audit green on all platforms, tagged v1.1.1 on 2026-11-10 and built, signed and notarized after the first approval of the `signing` environment; the draft has all 15 files (checksums match GitHub's digests) and release notes. Published on 2026-11-11 (https://github.com/hardwario/tower-bridge/releases/tag/v1.1.1); 1.1.2 followed on 2026-12-14. Open: submit its two Windows exes to AVG and Avast (docs/release.md step 5), left for later by the user; and see whether a running 1.1.0 offers 1.1.1 (tray item, banner, one notification), the first real update notice). Dependencies: `cargo update` (Tauri 2.12.5, tokio 1.54, rustls-webpki 0.103.16 for RUSTSEC-2026-0382), rusqlite 0.41 (bundled SQLite 3.54, for RUSTSEC-2026-0459), rust_xlsxwriter 0.102, npm patch and minor updates (marked 18.1.3, vite 8.3.6, vitest 5.1, playwright-core 1.65; versions published in the last two days skipped). Kept back: parking_lot 0.13 (crossterm and Tauri still use 0.12, so it would be in the tree twice), TypeScript 7 (svelte-check 4.7.8 still wants TypeScript 5 or 6), softprops/action-gh-release 3.0.4 (five days old, dependencies only). Seven parallel reviews (hardware, storage and MQTT, API security, service and CLI, Tauri shell, frontend, CI and release) found 39 issues; 33 are fixed, with tests where the code allows (see the CHANGELOG's 1.1.1 entry), one was already documented (the README asks for Safari 16.2 on macOS 11), and the rest are below. The version is 1.1.1 (unreleased). Checked: every command of the checklist in AGENTS.md, a simulated `run` against a local mosquitto (the relay's switch-back reaches the broker at a stop), a simulated app stopped by SIGTERM during a pulse (switched back, log complete), the palette and theme keys in Chrome. A final independent review of the whole diff found two regressions in these fixes (a failed switch-back retried at once instead of every second; an NFC write with a space reported as failed) and two gaps (a hung app ignored `kill`; the response header cap skipped lines without a colon), all fixed and tested.

Waiting for the user:

- Done on 2026-11-10 with the user's go-ahead (`gh api`): the `signing` environment requires the releaser's approval (self-review allowed, no admin bypass); the ruleset "Release tags" lets only admins create, move or delete `v*` tags; the ruleset "main" forbids force pushes and deletion; the default workflow token is read-only, Actions cannot approve pull requests, SHA pinning is required. Still open: 22 accounts have write access (5 admins, who can change these settings); fewer admins is an organization decision. The next release is the first with the approval step (docs/release.md, step 3).
- Dependabot for the GitHub Actions pins (`.github/dependabot.yml`, ecosystem `github-actions`) would keep the SHAs current; not added, since it opens pull requests.

Open from the review (not fixed):

- The `cross` images are pinned by digest in Cross.toml; whether cross 0.2.5 takes a digest together with `pre-build` shows in the Cross workflow on the pull request.
- Linux Open at Login: the auto-launch crate writes `Exec=` without quotes, so an AppImage in a folder with spaces does not start at login.
- Linux Open at Login quotes the program path in `Exec=` since 1.2.0; not yet tried at a real GNOME login with an AppImage in a folder with spaces.
- MCP over HTTP: batches are accepted under every protocol version, and an unknown `MCP-Protocol-Version` header is not answered with 400. Left lenient on purpose: a strict answer could break a client that sends its own newer version with `initialize`.
- Requests without a token may name `*.localhost` in `Host` (not in `Origin`); browsers and macOS resolve such names to loopback themselves, so DNS rebinding cannot use them.
- The Data page keeps the previous table while a custom date is incomplete (exports are disabled); a hint would need a text in five languages.
- Needs real hardware: the GPS CFG-PRT resend; a pulse across a sleep. Needs Windows: the termination handler in the GUI app (no console).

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
- The 32-bit Raspberry Pi build (`armv7-unknown-linux-gnueabihf`) starts under QEMU in the Cross workflow; it has not run on a real Raspberry Pi yet.
- The Debian packages for Raspberry Pi OS (`arm64`, `armhf`) have not run on a Raspberry Pi yet. On 2026-12-07 the user tried the amd64 build of the same package in a Debian 12 VM with a real bridge passed through over USB, both with `hid_ft260` blacklisted (hidraw, as on a Raspberry Pi) and through `i2c-dev`: install, the service reading both channels, unplugging the bridge, a reboot, a missing module, a bridge plugged in after the start, remove, reinstall and purge. Without hardware, the ARM packages were installed, run with `--simulate`, removed and purged in emulated `debian:bookworm` containers. Not tried yet: a Raspberry Pi OS kernel (`/sbin/modinfo hid_ft260` to confirm that it lacks the driver, so far seen only in its configurations) and the ARM binaries with a real bridge.
- Tried on real hardware on 2026-10-19 (macOS; Temperature Tag, CO2 Module, VOC-LP Tag, Relay Module, GPS Module, NFC Tag on channel 0; Humidity, Lux Meter and Barometer Tags on channel 1): every toolbox tool, the session commands, `run` with REST, MCP (HTTP and stdio) and MQTT against a local mosquitto, remote commands through it, the dashboard in a pseudo-terminal, Ctrl+C and SIGTERM, and a pulse switched back when `run` stops. Fixed after it: the GPS Module shows as soon as the receiver acknowledges its setup (its first report took up to 2 minutes), `toolbox voc` reports the preheat (up to 5 minutes; 90 s on this tag) and counts only values, `toolbox gps` prints text, `toolbox i2c-identify` names the modules' expanders, UART bridge, SGPC3 and receiver, `config get <group>` masks secrets, no "gone" log lines when the service stops. Not covered: a GPS fix (indoors), unplugging the bridge while the CLI runs.
- Formatting an empty NFC Tag when a URL is written (since 1.2.0) follows the NT3H2111 datasheet (byte 0 of block 0 written as `address << 1`, locks written back as read, capability container `E1 10 6D 00`); not yet tried on a real empty tag.
- The release dry run (`workflow_dispatch`, Actions, Release, Run workflow) has not been tried yet; `release.yml` is on `main` since 2026-10-19.
- Retained MQTT topics of a sensor that left while the app was closed stay on the broker (the published set lives in memory). Clear them by learning the retained topics at connect, or by storing the set.
- The Tauri capability grants `core:default`; the dashboard needs only `core:event:allow-listen` and `allow-unlisten` (and app commands). Narrow it once it can be checked on a running dashboard.
- Retained MQTT topics of a module that left while the app was off are cleared at the next start since 1.2.0; not yet tried with a real bridge.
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

- TOWER VOC Tag (SGP30): tried on 2026-12-06 in the desktop app on Linux with a Climate Module R2 on channel 0 and the tag in a Tag Module on channel 1, then on channel 0 next to the Climate Module; detection, values, unplugging and plugging back in and Rescan worked. The tag turned out to be a VOC-LP Tag (SGPC3), so this checked the shared driver with the SGPC3 only; the SGP30 itself (detection, a value every second, the 15 s warm-up, the baseline) still waits for a real VOC Tag.

- Two devices at one I²C address (GitHub issue #63): the warning (banner, `status`, log, `address_collision`; bursts of fast conversions at start and every 10 minutes) waits for a test with a Climate Module R2 and a Lux Meter Tag or a Barometer Tag on one channel, and with the same tags on the other channel for several hours without a warning.

- The tray menu's metric lines are added and removed at run time (`Menu::insert`, `remove`); check them on a macOS menu bar, a Windows tray and a Linux AppIndicator.

- Windows and Linux builds have not been tested on real hardware.
- Climate Module R2 (SHT30) has not been tested on real hardware.
