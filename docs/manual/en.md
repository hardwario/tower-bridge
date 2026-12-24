# TOWER Bridge user manual

TOWER Bridge shows the readings of the HARDWARIO TOWER Climate Module and TOWER sensor tags connected through the TOWER Bridge Module, keeps their history and switches the TOWER Relay Module. This manual describes version {version}.

## Introduction {#introduction}

You need:

- **TOWER Bridge Module** connected to the computer over USB.
- **TOWER Climate Module** (revision R1 or R2) for temperature, relative humidity, illuminance and barometric pressure.
- Optionally TOWER sensor tags, alone or next to the Climate Module:
  - **TOWER Humidity Tag** (with an HTS221, HDC2080, SHT20 or SHT30 chip, which the app shows after its name)
  - **TOWER Temperature Tag**
  - **TOWER Lux Meter Tag**
  - **TOWER Barometer Tag**
- Optionally a **TOWER Relay Module**, a latching relay you can switch from the app.
- Optionally a **TOWER NFC Tag**, which hands a web address of your choice to a phone that touches it.
- Optionally a **TOWER CO2 Module** (carbon dioxide), a **TOWER VOC-LP Tag** or **TOWER VOC Tag** (volatile organic compounds) and a **TOWER GPS Module** (position).

The app lives in the menu bar (macOS) or in the system tray (Windows, Linux). It keeps measuring when its window is closed.

## Getting started {#getting-started}

### Install {#install}

- **macOS:** open the DMG file and drag TOWER Bridge to Applications.
- **Windows:** run the EXE file. No installation is needed; the window uses WebView2, which is part of Windows 11.
- **Linux:** make the AppImage executable and run it. Install the udev rule from the project so the app can open the bridge without administrator rights.

### Connect the hardware {#connect}

Plug the Climate Module, and the Relay Module if you have one, into the Bridge Module and connect it over USB. The app finds the modules within a few seconds. After changing modules while the app runs, press **Rescan** on the Dashboard.

![How the hardware connects](diagrams/hardware.svg)

The Relay Module and the tags are optional, as the dashed outlines show.

The Bridge Module has two I²C channels, and sensors can be on both, for example the Climate Module indoors on channel 0 and tags outdoors on channel 1. The app looks on both channels and finds a tag plugged in while it runs within a minute.

### Menu bar and tray {#tray}

The icon shows the current value of the measurement chosen in the settings. Its menu opens the dashboard, lists all readings and the connection status, switches **Open at Login** and MQTT on or off, and quits the app. Closing the dashboard window keeps the app running. When several sensors measure a quantity, on both channels or side by side on one, such as the Climate Module and a Humidity Tag, each has a line of its own, channel 0 first: the first sensor's line says just *Temperature*, the others add their module, for example *Temperature (Humidity Tag)*. When a newer version of TOWER Bridge is out, the menu starts with **Update Available**, which opens its download page ([Updates](#updates)).

## Dashboard {#dashboard}

The Dashboard shows the Relay Module, the latest value of each measurement with its chart, the TOWER NFC Tag and TOWER GPS Module cards when they are connected, and the TOWER Bridge Module. **Collapse** at the bottom of the sidebar folds it to its icons; the arrow in the same place brings it back. Only what is connected now has a panel or a line; the readings of a module unplugged since stay on the Data page. **Last update** at the top tells when the latest measurement was taken. Next to it, **Interval** sets how often the sensors are measured, from 5 seconds to 3 minutes (20 seconds by default).

![The Dashboard](images/en/dashboard.webp)

### Charts {#charts}

![Parts of a chart panel](diagrams/chart-card.svg)

1. **Color:** picks the line color.
2. **Data source:** point at the ⓘ icon to see the module, the I²C channel, the address and the sensor behind the values.
3. **Reset:** returns to the selected time span.
4. **Maximize:** enlarges the chart; press it again, or <kbd>Esc</kbd>, to restore it.
5. **Move:** drag the panel to a new place; the order is remembered.
6. **Chart:** point at it to see the exact value and time.
7. **Min, avg, max:** for the visible range. Click one to show or hide its line in the chart.

Choose the time span above the charts, from 1 hour to 365 days. All charts on a page move together.

| To | Do this |
|---|---|
| Pan | Drag the chart left or right |
| Zoom | <kbd>Ctrl</kbd> + scroll (<kbd>⌘</kbd> + scroll on macOS), or pinch on a touchpad |
| Zoom into a range | <kbd>Shift</kbd> + drag |
| Return to the time span | Reset icon (4) |

A red edge at the top of a panel means the value is outside its alert limits; in the chart, the area beyond the limit is shaded light red.

When the same quantity is measured on both channels, for example temperature by the Climate Module and by the Humidity Tag, its panel shows both values, a line for each channel in its own color, and a row with min, avg and max for each below the chart. The colored dot at the start of a row picks that line's color, and the column heads switch the min, avg and max lines on or off. Click a row's name, for example *Humidity Tag*, to hide its line from the chart; the row turns gray, and another click brings the line back. One line always stays. The same goes for several sensors of one quantity on one channel, for example a Humidity Tag or a Temperature Tag next to the Climate Module: each has its own line, in a color no channel uses. A hidden line of such a sensor comes back when the window is closed.

![A panel with two sources](images/en/chart.webp)

### Relay Module {#relay}

![The Relay Module panel](images/en/relay.webp)

The relay is latching, so it keeps its position without power. Its state is **TRUE** (green LED on the module) or **FALSE** (red LED). After a power cut the app cannot know the position; the state is **Unknown** until you switch the relay once.

![Relay states](diagrams/relay-states.svg)

- **Activate TRUE** and **Activate FALSE** switch the relay.
- **Pulse TRUE** and **Pulse FALSE** switch to that state for the **Pulse duration** (0.5 s to 1 hour, 2 s by default) and then back. The button fills while the pulse runs. Click it again to end the pulse early.

![A pulse to TRUE](diagrams/relay-pulse.svg)

### CO₂, eCO₂ and VOC {#air}

CO₂ and VOC panels appear when a TOWER CO2 Module, a VOC-LP Tag or a VOC Tag is connected.

- **CO₂** in ppm. The first value comes about a minute after the start, while the module charges its capacitor; then it is measured with every measurement, at most every 16 seconds. The value is noise filtered and corrected for air pressure with the barometer, if there is one. The sensor corrects its own baseline every 8 days, so let fresh air into the room now and then; after a new start the values settle within a few days.
- **VOC** (total volatile organic compounds) in ppb. A VOC-LP Tag measures every 30 seconds, with the first values after about five minutes of warm-up; a VOC Tag measures every second, with the first value after about 15 seconds. With a humidity sensor on the same channel, the value is corrected for humidity.
- **eCO₂** in ppm, from a VOC Tag only: an estimate of CO₂ from the VOCs, not a measurement of CO₂.

Both sensors keep what they learned when the app restarts.

### GPS {#gps}

![The GPS card](images/en/gps.webp)

The GPS card appears when a TOWER GPS Module is connected. It shows whether the receiver has a position fix and how many satellites it uses; with a fix also the position, its accuracy, the altitude above sea level and the time from the satellites. The map beside it works without the internet: countries, rivers, lakes and towns, with the position as a red dot. Drag it to look around, zoom with the + and − buttons, Ctrl/⌘ and the scroll wheel, or a pinch; once the map has moved, a third button brings the position back to the middle. For streets, **Show on map** opens the position on OpenStreetMap. The first fix can take several minutes and needs a view of the sky; the green LED on the module lights up with a fix.

### TOWER NFC Tag {#nfc}

The TOWER NFC Tag holds a web address. A phone that touches it opens the address, for example a page about the room or the device. The card appears when the tag is connected and shows the address on the tag. Type a new one and press **Write**; without `https://` it is added for you. Addresses up to 240 characters fit. A tag without NDEF format is formatted by the first write; the card says so. For the [dashboard on a phone](#phone), press **Write dashboard link**: the tag gets the link with the read-only token, and phones on the same network open the dashboard from it. The field before the button holds the address phones use to reach this computer; leave it empty to use the address shown below it. Under **Phone dashboard shows**, choose **All values**, or **Only selected** and tick the measured values the dashboard should show. **Use token** puts the read-only token in the link; to write a link without it, turn on **Dashboard without token** in Settings, API & MCP. The button works once **Enable API server** and **Allow network access** are on. While the app follows a remote bridge, the link leads to the dashboard of that computer, with its address and read-only token; the remote bridge needs **Allow changes**.

### TOWER Bridge Module {#bridge}

Shows the modules found on each I²C channel (the Relay Module included). A TOWER LCD Module or TOWER Sensor Module is listed with the note **not supported**: the app finds it but does not use it. **Identify** blinks the LED on the Bridge Module. **Rescan** looks for modules again. With more than one Bridge Module plugged in, the card warns you: the app reads only one of them, the one whose LED blinks on **Identify**. Unplug the others, or readings from different setups can end up mixed. The card is always the last one on the Dashboard.

## Data {#data}

Shows the stored readings for the same time spans as the Dashboard, 1 hour up to 365 days, or for a custom range, as a table with the newest first. Each row averages a stretch of time that grows with the range; the line under the table says how long. **Export CSV** and **Export XLSX** save every individual reading of the selected range; XLSX files use your date and time format. XLSX files give each time twice, in local time and in UTC (the column **Time (UTC)**), so the hour repeated at the end of daylight saving time can be told apart; in CSV the `timestamp` carries the UTC offset. Exports have one row per measurement and I²C channel, and one per measurement of each further sensor on a channel (a Humidity Tag next to the Climate Module), named in the last column. The charts are on the Dashboard. When the app follows a [remote bridge](#remote-bridge), the table, the charts, the recent alerts and both exports come from the other computer; CSV files are saved as it writes them, with the temperature in the unit set there.

![Data](images/en/data.webp)

## Alerts {#alerts}

Set a lower limit (**Below**) and an upper limit (**Above**) for each measurement. When a value leaves its range, you get a notification. Limits apply on both channels; when a quantity is measured on both, the notification names the module.

![Alert limits](images/en/alerts.webp)

- **Hysteresis:** how far the value must return inside the limit before the alert ends, so that a value close to the limit does not raise alerts again and again.
- **Repeat after:** the shortest time between two notifications for the same limit. A value that leaves its range again sooner is notified once this time has passed, if it is still out of range.
- **Notify when back to normal:** also tells you when the value is in range again.
- **Bridge disconnected:** notifies you when no measurement arrives for a minute.

![How hysteresis works](diagrams/hysteresis.svg)

In the diagram the value rises above the limit: the alert starts and you get a notification (red bell). A dip into the hysteresis band does not end it. Only when the value falls below the band does the alert end, with a notification if **Notify when back to normal** is on (green bell).

**Send test** under Test notification checks that notifications reach you. On macOS, TOWER Bridge asks for permission to send notifications when it first starts; if they are turned off, **Send test** says so and **Open settings** opens the place to turn them on. Recent alerts are listed at the bottom.

## Settings {#settings}

- **General:** appearance (system, light, dark), language, date format, time format, decimal separator (a point or a comma; Automatic follows the language), temperature unit, the value shown next to the menu bar or tray icon, and open at login.
- **Bridge:** bridges on other computers that the app can follow, each with its own name ([Remote bridge](#remote-bridge)). The Bridge Module plugged into this computer needs no setting.
- **Measurement:** the sea-level pressure for the altitude estimate, and the I²C channels to look for sensors on (Automatic uses both).
- **Data:** how long readings are kept and where the data folder is.
- **About:** the version, and whether a newer one is out ([Updates](#updates)).

### Remote bridge {#remote-bridge}

The Bridge Module can also sit on another computer, such as a Raspberry Pi, that runs `tower-bridge-cli run` ([Command line](#cli)). Stop `run` there and switch on its API server with network access and changes: `tower-bridge-cli config set api.enabled true`, then the same with `api.allow_lan` and `api.allow_control`. Changes let this app switch the relay, write the NFC Tag and change alert limits. `tower-bridge-cli config get api.token` prints the access token. Then start `run` again.

In this app open Settings, click **Add bridge** under Bridge and fill in its **Name** (for example Office), **Address** (for example `raspberrypi.local`, with `:port` when it is not 8180) and **Access token**. Adding a bridge does not switch to it: choose it in the menu at the top of the sidebar, where **This computer** is the Bridge Module plugged in here. **Found on the network** under Bridge lists the computers whose API server announces itself (see [API and MCP](#api)); choosing one adds it as a new bridge with its IP address and port, so enter its access token. Its IP address can change when the router hands out a new one; a name such as raspberrypi.local stays valid. The Dashboard, relay, GPS, NFC and alerts then work as with a bridge on this computer, and the app reconnects by itself when the connection drops. The other computer records the history, checks the alert limits and publishes to MQTT: alert limits changed here are saved there, the measurement interval is set there, and Measurement, MQTT and API and MCP are hidden here.

Add one bridge for each computer, such as Office and Warehouse. The app follows only the selected bridge; its name is shown at the start of notifications, in the menu bar or tray menu, and under the title of the Alerts page. A name cannot be empty or the same as another bridge's. **Remove** deletes a bridge from the list at once, without asking; when it was the selected one, the app goes back to this computer. The choice is kept when the app restarts.

For an encrypted connection, also run `tower-bridge-cli config set api.tls true` there before starting `run`; its log and `tower-bridge-cli status` then show the certificate's SHA-256 fingerprint. Here, switch on **Encrypted connection (HTTPS)** and paste that fingerprint in **Certificate fingerprint**. The app connects only to a remote bridge whose certificate matches it and sends nothing, not even the token, to another one. If the certificate changes later (deleted and created anew there), the Dashboard says it does not match until you paste the new fingerprint; if nobody replaced it, someone may be listening in between.

Without HTTPS the token and the data travel unencrypted, so then use a remote bridge only on a network you trust. A VPN such as Tailscale or WireGuard also encrypts the connection and reaches the remote bridge from outside the local network; the address is then its address in the VPN. While the app follows a remote bridge it runs no API server, so `tower-bridge-cli` commands on this computer stop with exit code 3.

### MQTT {#mqtt}

![How other software connects](diagrams/integrations.svg)

MQTT is off by default. Switched on, the app publishes every reading to your own MQTT broker, for example Mosquitto or the one in Home Assistant; it does not run a broker itself. Enter the **Broker address**, and the port, TLS and login if the broker needs them. Changes apply at once, and the app reconnects by itself when the broker goes away. The status under the switch says whether it is connected.

Every reading is published as a retained message under the topic prefix (`tower` by default), with the I²C channel at the end: `tower/temperature/0`, `tower/humidity/0`, `tower/illuminance/0`, `tower/pressure/0` and `tower/altitude/0`. Sensors on channel 1 publish on `tower/temperature/1` and so on. A TOWER CO2 Module publishes on `tower/co2/0` (ppm), a VOC-LP Tag or a VOC Tag on `tower/voc/0` (ppb), a VOC Tag also on `tower/eco2/0` (ppm), and a TOWER GPS Module on `tower/gps/0/latitude`, `/longitude`, `/altitude` and `/satellites`. The relay state is published on `tower/relay/0` (the channel of the Relay Module) as `true`, `false` or `null` while it is unknown. `tower/status` says `online` while the app publishes and `offline` when it stops. A further sensor of a quantity on a channel, for example a Humidity Tag next to the Climate Module, publishes one level down, numbered from 1: `tower/humidity/0/1`. `tower/humidity/0` keeps the Climate Module's value. The numbers follow the order of the chips and their addresses, so they move when a sensor earlier in that order is added or removed.

With **Allow relay control** switched on, the relay accepts `true` or `false` on `tower/relay/0/set` and a pulse on `tower/relay/0/pulse`.

### API and MCP {#api}

The optional local server offers a REST API, Prometheus metrics and an MCP server for AI assistants; it is off by default. Changes such as alert limits, switching the relay or writing the NFC Tag need **Allow changes**. Other computers must send the access token shown in the settings. The **Read-only token** may only read the live values, the history and the alerts; **New** replaces it and ends the old one's access. With **HTTPS** switched on, they must also connect over HTTPS; the settings show the certificate fingerprint (SHA-256) to paste in Settings, Bridge on the computer that connects here. The certificate is kept in the data folder as `api-cert.pem` and `api-key.pem`; delete both and switch the API server off and on for a new one. With **Announce on the network** (on by default) and **Allow network access**, other computers on the network find this server under Found on the network in their Bridge settings.

### Dashboard on a phone {#phone}

A phone on the same network can show the live values and charts in its web browser, without an app. In the settings, turn on **Enable API server** and **Allow network access**, then open `http://<address of this computer>:8180/#t=<token>` on the phone, with the **Read-only token** from the settings after `#t=`. With `?metrics=temperature,humidity` after `/` the page shows only those values. The page only reads: it shows the values, the charts over the chosen span and the active alerts, in the phone's language and light or dark mode. Up to 6 pages can have it open at once, at most 2 from one phone. Anyone who touches the tag or sees the link can read the values while on the same network. A link with chosen values only chooses what the page shows: its token can still read the others. **New** next to the read-only token ends every link with the old one, so write the dashboard link to the tag again afterwards. With **Dashboard without token** switched on, anyone on this network can open the page without a token, and the NFC card can write a link without one. Without a token the dashboard opens only through an IP address, a `.local` name or a computer name without a domain. Such a page only reads, like the read-only token; the rest of the API, `/metrics` and MCP still need a token. There is nothing to renew and nothing to revoke: switch the setting off to close the page to phones without a token. With **HTTPS** switched on, the link starts with `https://` and the phone's browser warns that the connection is not private, because this computer made its certificate itself. Open the certificate's details and compare the start and end of its SHA-256 fingerprint, such as the first and last four pairs of characters, with the fingerprint in the settings under API & MCP. Continue only when they match. Without HTTPS the connection is plain HTTP, so use it only on a network you trust. The page removes the token from the address once it opens, so a bookmark or home screen icon made from the open page does not work: open the original link again. The NFC Tag can carry this link, see [TOWER NFC Tag](#nfc). Phones open the address written on the tag, so give this computer a fixed address, or reserve its address in the DHCP settings of your router. Names ending in `.local` do not work reliably on Android.

### Updates {#updates}

Once a day TOWER Bridge asks GitHub for the newest version; nothing else is sent. When a newer version is out, the menu bar or tray menu starts with **Update Available**, the Dashboard shows a banner, and a notification says so once per version. **Download** opens the version's page with its files and what changed. The app does not update itself.

To install the new version, quit TOWER Bridge from its menu, then:

- **macOS:** open the new DMG file and drag TOWER Bridge to Applications, replacing the old one.
- **Windows:** delete the old EXE file and start the new one. In portable mode, put the new EXE next to the `data` folder.
- **Linux:** delete the old AppImage, then make the new one executable and run it.

Deleting the old file before the new one first starts lets **Open at Login** move over to it. Settings and history are kept.

About, at the end of the settings, shows the version, the result of the last check and **Check now**. Switch off **Check for updates** to stop the daily check; **Check now** still works.

## Command line {#cli}

`tower-bridge-cli` is the headless sibling of this app, for a terminal or a computer without a desktop, such as a Raspberry Pi next to the bridge. It shares this app's settings and history:

- `tower-bridge-cli` alone opens a dashboard in the terminal: the values with charts, the relay, GPS, NFC, alerts and the log;
- `status`, `watch`, `relay`, `gps`, `nfc` and `export` print what the app shows, as text or as JSON for scripts;
- `tower-bridge-cli run` does what this app does, without a window: it records the history, checks the alert limits, publishes to MQTT and serves the [API](#api).

Only one of them runs at a time, because only one program can use the bridge. While this app runs, the commands go through its API server, so turn it on in [API and MCP](#api); switching the relay from there needs **Allow changes**. The full description is in docs/cli.md in the source code.

## Troubleshooting {#troubleshooting}

- **Bridge not connected:** check the USB cable. Only one program can use the bridge at a time, so quit other tools that may hold it.
- **Another TOWER Bridge is already running:** `tower-bridge-cli run` or its dashboard holds the bridge and this app's data. Stop it, then start the app again.
- **Remote bridge not reachable:** check the **Address**, that the other computer is on, and that `tower-bridge-cli run` runs there with `api.enabled` and `api.allow_lan` ([Remote bridge](#remote-bridge)).
- **Remote bridge refused the token:** print it again with `tower-bridge-cli config get api.token` on the other computer and paste it into **Access token**.
- **The remote bridge does not allow changes:** stop `run` there, run `tower-bridge-cli config set api.allow_control true` and start `run` again.
- **No permission (Linux):** install the [udev rule](#install) and reconnect the bridge.
- **No sensors found:** check that the modules and tags are seated properly and press **Rescan**. Leave the I²C channels on Automatic, or set the channel they are connected to.
- **Two devices at one I²C address:** a Lux Meter Tag or a Barometer Tag on the same channel as a Climate Module uses the address of the module's own sensor, and both give wrong values. Put the tag on the other channel. A Humidity Tag and a Temperature Tag can stay next to a Climate Module R2. Within a minute of connecting (within 10 minutes for a tag added later), the app warns with the banner **Two devices at one I²C address**, which names the sensor and the channel to move the tag to.
- **Relay state unknown:** switch the relay once with Activate TRUE or Activate FALSE.
- **No notifications:** allow notifications for TOWER Bridge in the system settings and use **Send test**.

## About {#about}

TOWER Bridge is open source under the MIT license, © HARDWARIO a.s. Documentation of the TOWER platform is at [docs.hardwario.com/tower](https://docs.hardwario.com/tower/); the hardware is sold in the [HARDWARIO online store](https://www.hardwario.store/).

TOWER Bridge contains software, fonts, icons and map data by others; their licenses are in the [Third-party notices](#notices).
