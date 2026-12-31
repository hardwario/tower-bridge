# Changelog

## 1.3.2 (2026-12-31)

- Relay pulses:
  - A pulse switches back also when the TOWER Relay Module does not answer at
    that moment (a bad contact): it is tried again every second. Until now
    the relay could stay switched over. The same for a pulse that fails
    halfway through its start.
  - A command that fails while a pulse runs no longer cancels the pulse's
    switch back.
  - Stopping the program during a measurement ends a running pulse at once.
  - Pulses end on time also without any sensor connected.
  - `tower-bridge-cli run` and `relay pulse` switch the relay back also when
    the program reading their output ended first (`run 2>&1 | tee log` and
    Ctrl+C).
- Relay commands over MQTT: a command for a channel without a relay no longer
  replaces a valid one sent just before it, and a pulse without a state that
  follows a switch at once goes the opposite way from it.
- Alerts:
  - An alert with a high limit below its hysteresis, such as 5 lx with the
    default hysteresis of 10 lx, now ends; it used to stay active for good.
  - Setting the computer's clock back no longer holds notifications.
  - Two changes of one limit at the same moment over the API or MCP are both
    kept.
- CO₂ and VOC values from before the computer slept no longer count as current
  after it wakes, and a CO2 Module on a channel left out by the I²C channel
  setting keeps its state.
- Dashboard: after a failed load the charts are loaded again with the next
  reading; a zoomed chart shows new readings; a failed save of the settings no
  longer discards a change made after it; values and charts go on after the
  clock was set back.
- Dashboard for phones: no old values while the bridge is disconnected, and
  changed alert limits show without reopening the page.
- Settings: a new interval or I²C channel chosen while switching between
  bridges is no longer lost. `sudo tower-bridge-cli config set` leaves the
  file with the service's user, who could not read it afterwards.
- MQTT: a retained value cleared just as the connection dropped is cleared
  again after reconnecting.
- Local API: a client that does not read its answers no longer holds a
  connection for ever; 64 of them blocked the server. A request that a browser
  marks as sent by another web site's page is refused also when it carries no
  `Origin`. Errors are JSON
  also for a wrong method, a bad path or a body that is too large, and a URL
  too long for the NFC Tag gives 400 instead of 500.
- Remote bridge and command line: an alert or a module that a newer version on
  the other side reports no longer fails `status` or a rescan. On Windows,
  commands next to `tower-bridge-cli run` are no longer refused when a remote
  bridge is selected in the app.
- `tower-bridge-cli` no longer crashes when stderr is closed.
- macOS: turning on Open at Login after it was switched off in System Settings
  opens System Settings instead of adding a second login item. The app could
  hang at the start when the bridge answered at the same moment.
- Exports: a failed export (the old file open in Excel on Windows) leaves no
  `.part` file behind.
- Updated dependencies, among them zbus for three security advisories on Linux
  (RUSTSEC-2026-0724, RUSTSEC-2026-0740, RUSTSEC-2026-0741).

## 1.3.1 (2026-12-24)

- Dashboard link on the NFC Tag, with different versions side by side:
  - `nfc write-dashboard` of `tower-bridge-cli` 1.2.0 to 1.2.2 works with a
    newer running TOWER Bridge again. Only its `--channel` is refused, with a
    message that says what to use instead.
  - Next to a running 1.2.0 to 1.2.2, `--metrics` and `--no-token` were
    ignored: the tag got a link with every value and the read-only token,
    although the command reported success. The command, and the desktop app
    following such a remote bridge, now writes nothing and says that the other
    side needs an update.

## 1.3.0 (2026-12-24)

- **MQTT, changed topics:** a further sensor of a quantity on a channel now
  publishes under a number, `tower/humidity/0/1`, instead of the sensor ID of
  versions 1.2.0 to 1.2.2 (`tower/humidity/0/sht20-40`), so no topic names
  hardware. Subscriptions and automations that use the old topics need the new
  ones; the old retained topics are cleared at the first start. The channel's
  own topics (`tower/humidity/0`) do not change (see
  [docs/mqtt.md](docs/mqtt.md)).
- Two devices at one I²C address: a Lux Meter Tag or a Barometer Tag on the
  same channel as a Climate Module makes both read wrong values that look
  plausible. The Dashboard, `tower-bridge-cli status`, the log and the API
  (`address_collision`) now warn about it and name the channel to move the tag
  to (see [docs/hardware.md](docs/hardware.md)).
- The TOWER LCD Module and the TOWER Sensor Module are found and shown as not
  supported, on the TOWER Bridge Module card, in the sidebar, in
  `tower-bridge-cli status` and in `modules` of the API and MCP, instead of
  being ignored without a word.
- Dashboard for phones: the link chooses the values to show
  (`/?metrics=temperature,humidity`) instead of an I²C channel, on the NFC
  card, in the API (`metrics`) and in the CLI (`--metrics`). A tag written
  with a channel shows all values.
- Dashboard for phones: the setting **Dashboard without token**
  (`api.public_dashboard`, off by default) lets devices on the network open it
  without a token, and the link may then leave the token out (`--no-token`).
- Dashboard for phones: it is at `/` (links to `/d` keep working), new
  read-only tokens have 16 characters, so the link is shorter, and its status
  line lists the modules of every channel.
- Remote bridge: **Write dashboard link** writes the link of the bridge the
  app follows.
- Local API: `POST /api/v1/nfc/dashboard` refuses fields it does not know.
  `nfc write-dashboard` of `tower-bridge-cli` 1.2.0 to 1.2.2 still sends the
  channel and is refused, so update the command line tool with the app.
- Local API: every response carries security headers
  (`X-Content-Type-Options`, `Referrer-Policy`, `Content-Security-Policy`),
  and one address gets at most 2 event streams with the read-only token.
- Remote bridge: a module or a metric that a newer version on the other
  computer reports and this one does not know no longer breaks the connection.

## 1.2.2 (2026-12-15)

- A reading taken while the TOWER Bridge Module recovered from an I²C timeout
  could be wrong and raise a false alert: on 2026-12-15 a Humidity Tag's
  SHT20 read 71.7 °C once between readings of 26.7 °C. The bridge no longer
  repeats a failed read of a sensor that sends its value only once (SHT20,
  SHT30, VOC-LP Tag, VOC Tag); that one value is missing instead. The NFC Tag
  repeats such a read together with its block address.

## 1.2.1 (2026-12-15)

- Menu bar and tray: each sensor of a quantity has a line of its own, such as
  *Temperature (Humidity Tag)* below *Temperature*, instead of all values on
  one line with the I²C address of the further sensors.

## 1.2.0 (2026-12-15)

- Local API: `/api/v1/events` streams new readings, module changes and active
  alerts as Server-Sent Events, so a dashboard needs no polling (see
  [docs/api.md](docs/api.md#live-events)).
- Local API: the event stream also carries the Relay Module, the NFC Tag, the
  GPS Module and each alert as it triggers or recovers, and
  `POST /api/v1/device/rescan` answers with what it found.
- Remote bridge: in Settings, Bridge, the desktop app can follow a TOWER Bridge
  Module on another computer, such as a Raspberry Pi running
  `tower-bridge-cli run`, through its API: the Dashboard, relay, GPS, NFC and
  alerts work as with a local bridge, and the app reconnects by itself (see
  the manual's Remote bridge section). An address that leads back to this
  computer gets a message of its own.
- Remote bridges: Settings keeps several remote bridges, each with a name,
  and a menu at the top of the sidebar switches between them and this
  computer. The app follows the selected one, and notifications, the tray and
  the Alerts page name it.
- Local API: with network access on, **HTTPS** (`api.tls`) makes other
  computers connect over HTTPS, with a self-signed certificate created in the
  data folder (`api-cert.pem`, `api-key.pem`); its SHA-256 fingerprint shows
  in Settings, in the log and in `tower-bridge-cli status`. Plain HTTP still
  works over loopback and gets `400 https_required` from the network
  (see [docs/api.md](docs/api.md#https)).
- Remote bridge: **Encrypted connection (HTTPS)** in Settings, Bridge connects
  to a remote bridge with HTTPS on. Its certificate's fingerprint is pasted
  there like the token; nothing, not even the token, is sent to a certificate
  with another one, and the Dashboard says when it does not match (see the
  manual's Remote bridge section).
- Remote bridge: an instance whose API server allows network access announces
  itself over mDNS as `_tower-bridge._tcp`, and the desktop app offers the
  ones it finds under **Found on the network**; choosing one adds it as a new remote bridge. Instances that already allow
  network access start announcing after the update; **Announce on the
  network** in API & MCP (`api.announce`) turns it off.
- Remote bridge: the charts, the Data page, the recent alerts and the CSV and
  XLSX exports read the history of the other computer. A CSV is saved as the
  bridge writes it; an XLSX uses this app's labels, time zone and temperature
  unit. `GET /api/v1/readings/range` gives the time of the first and the last
  stored reading.
- XLSX exports have a **Time (UTC)** column right after the time, so the
  hour repeated at the end of daylight saving time can be told apart. The
  columns after it move one to the right; CSV exports are unchanged.
- A TOWER Humidity Tag with an HTS221, an HDC2080 or an SHT30 (at `0x44`)
  measures temperature and humidity, like one with an SHT20 before. The TOWER
  Bridge Module card, the sidebar and `tower-bridge-cli status` name the
  tag's chip, for example "TOWER Humidity Tag (SHT20)".
- An SHT20 reading of all zeros is refused instead of showing −46.85 °C.
- TOWER VOC Tag (Sensirion SGP30): TVOC in ppb every second, humidity
  compensated, with its learned baseline kept between runs, everywhere the
  VOC-LP Tag's TVOC goes. Its module `voc_tag` and its metric `eco2` in the
  API are unknown to a CLI of an older version: use the CLI of the same version
  as the app.
- eCO₂ from the TOWER VOC Tag (ppm, estimated from the VOCs) as a metric of its
  own: Dashboard panel and chart, alerts, history, CSV and XLSX export (column
  `eco2_ppm` after `voc_ppb`), MQTT `tower/eco2/<channel>`, REST, Prometheus
  `tower_bridge_eco2_ppm` and MCP. Versions 1.0.0 to 1.1.1 started later on
  the same data folder record no history.

- Every sensor found is measured, also next to another one of the same
  quantity on a channel: a Humidity Tag or a Temperature Tag next to a Climate
  Module R2, or Lux Meter Tags at `0x44` and `0x45`
  ([#2](https://github.com/hardwario/tower-bridge/issues/2)). Before, such a
  tag was found but not measured. Each further sensor has its own line on the
  Dashboard, columns on the Data page, rows in CSV and XLSX exports (a new last
  column names it), alerts with the same limits, and its values in the tray
  menu, notifications, `status`, `watch` and the terminal dashboard.
- MQTT: a further sensor publishes one level down, under its sensor ID:
  `tower/humidity/0/sht20-40`. The topic stays the same when other sensors
  are plugged in or removed. The channel's topics keep their values, and the
  sensor behind them stays the same while it is plugged in.
- REST, MCP and Prometheus: a further sensor's readings, history series and
  alerts carry a `sensor_id` (`sht20-40`); the history has `sensor_ids` next
  to `channels`.
- Docs and manual: which tags share an I²C address with a Climate Module and
  belong on the other channel.
- A Climate Module R1 is recognized only when all four of its parts answer at
  their default addresses. A Humidity Tag and a Temperature Tag on one channel
  were taken for an R1 before; now they show as the two tags.
- **Rescan** looks for the NFC Tag and the GPS Module right away, with the
  sensors. Before, one plugged in later was found only at the next
  once-a-minute probe.
- `tower-bridge-cli` and the MCP stdio bridge send the access token only to
  the API server of the instance running in the data folder (its port is in
  `api-port.txt`), not to whatever program listens on the configured port.
  Next to a TOWER Bridge older than 1.2.0 the CLI stops with exit code 3.
- The dashboard window may only listen to the app's events and call its
  commands, instead of the whole default set of Tauri permissions.
- The Linux CLI builds use the `cross` images pinned by digest, so a moved
  tag cannot change what they are built in.
- Linux: Open at Login works for an AppImage in a folder with spaces. An
  entry written by an earlier version is corrected at the next start.
- MQTT: the retained topics of a module unplugged while the app was off are
  cleared at the next start. The app keeps the topics it published in
  `mqtt-topics-<broker>.json` in its data folder, one per broker.
- NFC: a TOWER NFC Tag without NDEF format is formatted when a URL is first
  written to it, in the app, the CLI and the API. Before, it had to be formatted with a
  phone app first, and the API answered 409 `not_formatted`.
- Dependencies: Tauri 2.13.1 (fixes a crash when the tray icon is dropped
  off the main thread and a deadlock in looking up the focused window),
  Svelte 5.61, Vite 8.4.3, rust_xlsxwriter 0.106, and other updates.

- `tower-bridge-cli` for 32-bit Raspberry Pi OS
  (`armv7-unknown-linux-gnueabihf`, a Raspberry Pi 2 or newer).
- Debian packages of `tower-bridge-cli` for Raspberry Pi OS (`arm64` and
  `armhf`). They install the udev rule and a system service that runs
  `tower-bridge-cli run` as the user `tower-bridge`, with its data in
  `/var/lib/tower-bridge`.
  The service runs with systemd's restrictions.

- Local API: `/api/v1/events` streams new readings, module changes and active
  alerts as Server-Sent Events, so a dashboard needs no polling (see
  [docs/api.md](docs/api.md#live-events)).
- Local API: a second, read-only token (Settings, API & MCP) reads only the live
  events, the readings and the alerts, and holds at most 6 of the 8 event
  streams (see [docs/api.md](docs/api.md#access)).
- Local API: a live, read-only dashboard for phones at `/d`, opened with the
  read-only token after `#t=` (see
  [docs/api.md](docs/api.md#dashboard-for-phones)). The page removes the
  token from its address once it opens. The live events' `snapshot` carries
  the app's `temperature_unit`.
- NFC Tag: **Write dashboard link** writes the link to the dashboard for
  phones, with this computer's network address and the read-only token
  (`POST /api/v1/nfc/dashboard`, `tower-bridge-cli nfc write-dashboard`).
  A link can show one I²C channel only (`/d?ch=1`).

## 1.1.2 (2026-12-14)

- Relay: a timed pulse no longer ends up to 1 ms before its time (1.1.1
  rounded its end by the wall clock down to the millisecond).
- A calmer progress indicator (a card waiting for its first value, Identify,
  Rescan, Check now, an NFC write): a short arc turning once a second on a
  faint ring, instead of an open arc that turned faster and seemed to spin
  in its centre too.
- Dependencies: Tauri 2.13.0, rusqlite 0.44 with SQLite 3.55, serde_json
  1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659; the
  local API reads JSON from the network), url 2.5.9 (RUSTSEC-2026-0592),
  rustls 0.23.49, tokio 1.54.2, rust_xlsxwriter 0.105, Svelte 5.60, Vite 8.4,
  and other updates. Building from source needs Node.js 26, the current LTS,
  instead of 22.

## 1.1.1 (2026-11-10)

- Alerts: a value that leaves its range again within **Repeat after** of the
  last notification is notified once that time has passed, if it is still out
  of range. Before, such an alert stayed silent however long it lasted.
- Relay: a timed pulse running while the computer sleeps ends at its time
  after the wake, not as much later as the sleep lasted. A pulse is no longer
  cut short, with the relay left switched over, when the sensors stop
  answering and the bridge is opened again.
- The desktop app quits as with **Quit** when the system or `kill` ends it
  (SIGTERM, SIGINT, SIGHUP on macOS and Linux): a running relay pulse is
  switched back and the sensors' state is saved. Its log keeps its last lines
  and records crashes of its background threads.
- MQTT: when the app or `run` stops during a relay pulse, the broker gets the
  switched-back state before `offline`. A broker that accepts the connection
  and then drops it (the same client ID in use elsewhere, for example) is
  tried again after a growing delay, not every second.
- Settings: a setting written by a newer version of TOWER Bridge is kept when
  an older one (a CLI next to a newer app, for example) saves the file.
- Local API: one address on the network holds at most 16 of the 64
  connections, and a request that is not complete 30 seconds after its first
  byte is closed, so a host on the network cannot block the API without the
  token. MCP requests need a string or integer `id`; the stdio bridge answers
  a batch with an error instead of nothing.
- NFC Tag: spaces, line breaks and other control characters in a URL are
  percent-encoded, when read (a phone may have written anything) and when
  written.
- Charts: zoomed to a few days, the time axis shows the date once a day and
  the time at the other ticks, instead of one date several times. Panning a
  zoomed chart no longer stops at an invisible edge while data loads. A value
  just below zero shows as 0.0, not -0.0.
- Dashboard: Escape in a chart's colour palette closes only the palette, not
  a maximized card. The palette and the theme buttons in the sidebar take the
  arrow keys, and screen readers read the legend's values with their names.
  The Data page offers no export while a custom date is incomplete.
- GPS Module: a receiver that missed its setup at power-up gets it again (it
  kept sending NMEA, which held the bus for seconds every 5 s).
- A Humidity Tag with an HDC2080 is no longer taken for one with an SHT20 (it
  showed -46.85 °C); the HDC2080 is not supported.
- Updates: a release candidate published without GitHub's pre-release mark is
  not offered, and an answer that cannot be read is tried again the next day,
  not every hour.
- Open at Login: a development build never takes the login item over, also
  when the program that turned it on is gone.
- The tray's MQTT item no longer waits for a settings save on the main thread,
  which could freeze the tray.
- CLI: `config set api.token` refuses a token shorter than 16 characters
  instead of storing a random one. Ctrl+C ends `relay pulse` with exit code
  130 and one JSON object, and stops `gps` at once. The dashboard following
  another instance shows that instance's error (a refused token, say) instead
  of "no answer".
- Dependencies: Tauri 2.12.5, rusqlite 0.41 with SQLite 3.54
  (RUSTSEC-2026-0459), rustls-webpki 0.103.16 (RUSTSEC-2026-0382; MQTT over TLS
  and the update check), and other updates.
- Releases: the Windows signing step uses no cached tools, the draft release
  takes exactly the expected files, and a weekly audit checks the
  dependencies for new advisories.

## 1.1.0 (2026-10-23)

- Update notices: once a day the app asks GitHub for the newest release
  (nothing else is sent). When a newer version is out, the tray menu starts
  with **Update Available**, the Dashboard shows a banner with **Download**,
  and a notification says so once per version. The app does not install
  anything itself; the manual's Updates chapter says how to put the new
  version in place. *Settings → About* shows the result of the last check,
  has **Check now**, and switches the daily check off (**Check for updates**,
  on by default).

## 1.0.1 (2026-10-19)

- macOS: notifications work again. They go through the system's current
  notification framework, which 1.0.0's notification library no longer
  reached on current macOS (nothing appeared, not even a permission request).
  TOWER Bridge asks for permission when it first starts, shows notifications
  also while the dashboard is in front, and opens the dashboard when one is
  clicked. If notifications are turned off, **Send test** in Alerts says so
  and **Open settings** opens the place to turn them on.
- macOS 13 and newer: **Open at Login** registers TOWER Bridge itself as a
  login item, listed by name and icon under Open at Login in System Settings,
  instead of a background item listed as "HARDWARIO a.s.". The launch agent
  of 1.0.0 is replaced when the app starts.

## 1.0.0 (2026-10-19)

The first version: a tray app for the HARDWARIO TOWER Bridge Module (FTDI
FT260) on macOS, Windows and Linux, continuing the command line tool
hardwario/enmon.

### Hardware

- TOWER Climate Module R1 and R2, and the Humidity, Temperature, Lux Meter and
  Barometer Tags, on either I²C channel of the bridge, found part by part,
  also when plugged in while the app runs, including the tags' alternative
  addresses (Temperature Tag 0x49, Lux Meter Tag 0x45).
- TOWER CO2 Module (Senseair LP8): CO₂ in ppm, filtered and pressure
  compensated with the barometer, at most every 16 s. The sensor's state and
  its automatic baseline correction survive restarts.
- VOC-LP Tag (Sensirion SGPC3 in ultra-low-power mode): TVOC in ppb every
  30 s, humidity compensated; the learned baseline survives restarts.
- TOWER Relay Module (TCA9534A or TCA9534): state TRUE, FALSE or unknown
  (JSON `true`, `false`, `null`), switched or pulsed to either state for 0.5 s
  to 1 hour (2 s by default); a pulse running when the app or the service
  stops is switched back.
- TOWER GPS Module (u-blox SAM-M8Q): fix, satellites, position, accuracy,
  altitude and satellite time; shown as searching about a second after the
  receiver powers up, although its first report can take two minutes.
- TOWER NFC Tag: shows the URL on the tag and writes a new one as an NDEF URI
  record that phones open when they touch the tag.
- More than one TOWER Bridge Module plugged in: the card and the tray say so
  (only one is read; Identify shows which).

### App

- Menu bar or tray icon with a value of your choice, and the readings of every
  sensor in its menu.
- The HARDWARIO TOWER logo at the top of the sidebar (its symbol on the
  folded rail), white where it is grey in dark mode.
- The dashboard window opens tall enough for the whole sidebar (820 px, or
  what the screen has room for).
- Dashboard: a panel per measurement with a line per channel, min, avg and max
  that toggle their lines, value and time under the pointer, time spans from
  1 hour to 365 days, drag to pan through all stored data, Ctrl/⌘+scroll,
  pinch or Shift+drag to zoom, line colours from a palette that works in light
  and dark mode, alert limits as a light red band, lines hidden from the
  legend, panels rearranged by dragging and maximized. Spans of weeks to a
  year load at once from an hourly summary. The measurement interval (5 s to 3 min, 20 s by default) is
  set in its header.
- Every chart and card names its data source: module, I²C channel, address
  and part.
- Relay card with Manual control and Pulse control rows; the running pulse
  fills its button and ends early on a second click.
- GPS card with an offline map (Natural Earth countries, rivers, lakes and
  towns, the town names in the app's language) and a link to OpenStreetMap.
- NFC card to read and write the tag's URL.
- Data page: the readings as a sortable table for the Dashboard's time spans
  or custom dates, CSV and XLSX export.
- Alerts with limits, hysteresis and a repeat interval for every measurement,
  notifications when a value leaves its range and when it is back, and when
  the bridge is disconnected.
- Settings for theme (system, light, dark), language (English, Czech, Slovak,
  German, Polish), date and time format, decimal separator, °C or °F, the
  tray value, open at login, the sea-level pressure for the altitude
  estimate, the I²C channels, data retention.
- A user manual in all five languages inside the app, with screenshots and
  diagrams that follow the theme, and the third-party notices (every library,
  font, icon set and map source with its license).
- One file per platform: a portable Windows exe, a macOS dmg, a Linux
  AppImage. The Windows exe and the Windows command line tool are signed by
  HARDWARIO a.s. (Authenticode, timestamped); the macOS app, its dmg and the
  macOS command line tool are signed with Developer ID and notarized.

### Integrations

- MQTT client for your broker (Mosquitto, Home Assistant; TLS and login
  optional): every reading as a retained value on `tower/<metric>/<channel>`
  (`temperature`, `humidity`, `illuminance`, `pressure`, `altitude`, `co2`,
  `voc`), the GPS position on `tower/gps/<channel>/latitude`, `/longitude`,
  `/altitude` and `/satellites`, the relay on `tower/relay/<channel>` with
  `/set` and `/pulse` commands when allowed, and `tower/status` (`online`,
  and `offline` as the last will).
- Local HTTP server, off by default: a REST API with an OpenAPI description,
  Prometheus metrics and an MCP server for AI assistants (Streamable HTTP,
  protocol 2026-07-28 and earlier, and a `--mcp-stdio` bridge). Read-only
  unless "Allow changes" is on; network access needs a token.
- JSON keys are lowercase with underscores everywhere; durations are integer
  milliseconds (`_ms`).
- The REST API reads and writes the NFC Tag (`/api/v1/nfc`) and reports the
  MQTT connection in `/api/v1/status`.

### Command line

- `tower-bridge-cli`, the headless sibling of the app, sharing its settings
  and history: a terminal dashboard (values with charts, relay, GPS, NFC,
  alerts, log); `status`, `watch`, `relay`, `gps`, `nfc`, `identify`,
  `rescan`, `export`, `alerts` and `config` as text or JSON; `run`, the
  service without a window (history, alerts, MQTT, REST, MCP) for a
  Raspberry Pi or a server; `mcp`; and the bring-up tools under `toolbox`.
  While the app or the service holds the bridge, the commands go through its
  API server. Documented exit codes; release archives for Linux (x86_64 and
  64-bit ARM), macOS and Windows.
- One instance per data folder: the app says so when `tower-bridge-cli run`
  already holds it.
