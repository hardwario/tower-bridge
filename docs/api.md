# Local API and MCP server

TOWER Bridge can run a small HTTP server with:

- a **REST API** (`/api/v1/…`) for scripts, dashboards and home automation,
- **Prometheus metrics** (`/metrics`) for Grafana and friends,
- an **MCP server** (`/mcp`) so AI assistants can read the sensors.

Everything is off by default: the API server and the MCP endpoint (a separate
switch). Turn them on in **Settings → API & MCP** (MQTT is in **Settings →
MQTT**), or with `tower-bridge-cli config set api.enabled true` and
`api.mcp true` for `tower-bridge-cli run`. The server can be turned off or
moved to another port at any time; no restart is needed.

## Access

| Setting | Effect |
|---|---|
| *Allow network access* off (default) | Listens on `127.0.0.1` only. Local clients need no token. |
| *Allow network access* on | Listens on all interfaces. Every request must carry the token, except the files of the [dashboard for phones](#dashboard-for-phones). |
| *HTTPS* on (with network access) | Other computers must use HTTPS ([HTTPS](#https)). |
| *Allow changes* off (default) | Read-only. |
| *Allow changes* on | Clients may change alert limits, blink the bridge LED, look for the sensors again, switch the relay and write the URL on the NFC Tag (which phones then open). |
| *Read-only token* | A second token that only reads; see below. |
| *Dashboard without token* (`public_dashboard`) | With network access, requests from the network without a token read like the read-only token, for the [dashboard for phones](#dashboard-for-phones). |

Send the token from the settings page as `Authorization: Bearer <token>`. A
request with a valid token is always accepted.

The *Read-only token* from the same page may only `GET` `/api/v1/events`,
`/api/v1/readings` and `/api/v1/alerts`, what a dashboard needs. Any other
request with it, `/api/v1/status` and `/mcp` included, gets 403 `read_only`;
without a token (*Dashboard without token*) such a request gets 401.
**New** next to a token replaces it: new requests with the old one are refused
at once, and its open event streams end at their next event.

Requests without a token are accepted only if they come over loopback and their
`Host` header names `localhost`, `127.0.0.1` or `[::1]`, and their `Origin`, if
present, is an `http` or `https` page on one of those. A request that a
browser marks as sent by another site's page (`Sec-Fetch-Site: cross-site`)
without an `Origin` is refused too, except a link followed from there. That
blocks web pages from reaching the API through DNS rebinding or cross-site
requests.

Every response carries `X-Content-Type-Options: nosniff`,
`Referrer-Policy: no-referrer` and a `Content-Security-Policy` that lets a
page load only the server's own files and not be shown in a frame.

With network access on and HTTPS off, the traffic is plain HTTP: anyone who
can watch the network sees the token and the readings, and with *Allow
changes* on can switch the relay or rewrite the NFC Tag with that token. Turn
HTTPS on, or use it only on a network you trust.

With network access on, the server also announces itself over mDNS (DNS-SD)
as `_tower-bridge._tcp`, so the desktop app can offer it under *Found on the
network*. The instance is named after the computer's host name and its TXT
record holds `version=<version>`; the token is not announced. The
announcement starts and stops with the server, and *Announce on the network*
(`api.announce`, on by default) turns it off.

The server serves up to 64 connections at once, at most 16 of them from one
address on the network (local clients are not limited). It closes a
connection that waited 30 seconds for an answer: idle after its last
response, or with a request still not complete 30 seconds after its first
byte. It also closes one whose client took nothing of its answer for 30
seconds.

### HTTPS

With *HTTPS* on (`api.tls`, together with `api.allow_lan`), the server takes
TLS and plain HTTP on the same port. A client that starts a TLS handshake gets
HTTPS. Plain HTTP is served only over loopback (`127.0.0.1`, `localhost`), so
the CLI, the MCP stdio bridge and local scripts work as before; from any other
address, this computer's own network address included, it gets `400` with
`{"error": {"code": "https_required", ...}}` and the connection is closed.

The certificate is self-signed. It is created when the server first starts
with HTTPS and kept in the data folder as `api-cert.pem` and `api-key.pem` (the
key readable by its owner only). No certificate authority vouches for it:
compare its SHA-256 fingerprint with what the client shows before trusting it.
The fingerprint is shown in Settings, API & MCP, in the log when the server
starts, and by `tower-bridge-cli status`; on the client, for example:

```sh
openssl s_client -connect raspberrypi.local:8180 </dev/null | openssl x509 -noout -fingerprint -sha256
```

`curl -k` connects without checking the certificate. The desktop app following
a remote bridge over HTTPS takes this fingerprint in Settings, Bridge and
connects to no other certificate.

For a new certificate, stop the server, delete both files and start it again;
clients that trusted the old one must trust the new one. When one of the files
is missing or cannot be read, the server does not start and says so, rather
than replacing the certificate behind the clients' back.

## REST API

Values are SI units: temperature °C, relative humidity %, illuminance lx,
pressure **Pa**, altitude m; CO₂ and eCO₂ in ppm, TVOC in ppb. Timestamps and
durations are milliseconds (`_ms`).
JSON keys are lowercase with underscores (`bucket_ms`, `pulse_until`, …). Time parameters
accept Unix milliseconds or RFC 3339. The OpenAPI description is at
`/api/v1/openapi.json`.

Sensors can sit on I²C channel 0 and 1 of the Bridge Module, for example a
Climate Module on channel 0 and sensor tags on channel 1. Readings, sensors and
alerts carry their `channel`. A further sensor of a quantity the channel
already measures (a Humidity Tag next to a Climate Module) has a series of its
own: its readings, sources and alerts also carry a `sensor_id`, the part and
its I²C address in hex (`sht20-40`, `tmp112-48`, `opt3001-45`). The channel's
own series has none. A source whose readings look like two devices answering
at its address (a Lux Meter Tag next to a Climate Module on one channel) has
`"address_collision": true`, in `/api/v1/status` and in MCP `get_device_status`
(where `/api/v1/status` leaves the field out when it is false).

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/status` | App version, device state (with the channel, module, sensor and I²C address behind each value, and in `device.modules` each module found on each channel, such as `{"module": "lcd_module", "channel": 0, "supported": false}`; the TOWER LCD Module and the TOWER Sensor Module are found but not supported), the relay, the NFC Tag (`nfc`), the MQTT connection (`mqtt`: `{"status": "connected", "address": "broker:1883"}`, or `disabled`, `connecting` with the last `error`, `error` with a `message`), `sample_interval_ms`, last reading time, active alerts, whether `mcp` and `allow_control` are on |
| GET | `/api/v1/readings/latest` | Latest reading of each channel and of each further sensor (`stale: true` while the bridge is disconnected); 404 `no_data` before the first measurement |
| GET | `/api/v1/readings?hours=24&max_points=500` | Averaged history (`from`, `to` also accepted), columnar like the dashboard charts |
| GET | `/api/v1/readings/range` | Time of the first and the last stored reading, `{"first": …, "last": …}` in Unix milliseconds; 204 when none are stored |
| GET | `/api/v1/readings.csv?from=…&to=…` | Individual readings as CSV, one row per measurement and channel or further sensor, named in the last column `sensor_id`, as the app exports them (the further sensors' rows follow those of the channels, both in time order): the temperature in the unit of the settings (`temperature_c` or `temperature_f`), pressure in hPa; the headers name the units |
| GET | `/api/v1/events` | Live readings, module changes and active alerts as Server-Sent Events, see [Live events](#live-events) |
| GET | `/api/v1/alerts` | Alert rules and active alerts |
| GET | `/api/v1/alerts/log?limit=50` | Recent alert events |
| GET | `/api/v1/alerts/{metric}` | One rule (`temperature`, `humidity`, `illuminance`, `pressure`, `co2`, `voc`, `eco2`) |
| PATCH / PUT | `/api/v1/alerts/{metric}` | Update fields of a rule: `enabled`, `min`, `max`, `hysteresis`, `cooldown_ms`, `notify_recovery`, in SI units (pressure in Pa), e.g. `{"enabled": true, "max": 26}` *(changes)* |
| POST | `/api/v1/device/identify` | Blink the bridge LED *(changes)* |
| POST | `/api/v1/device/rescan` | Look for the sensors again *(changes)*; answers `{"ok": true, "status": "found", "sources": […]}` or `"status": "no_module"` |
| GET | `/api/v1/relay` | Relay Module state: `{"state": true, "channel": 0, "address": 59, "pulse_until": null}`; `state` is `true`, `false` or `null` (unknown); 404 without a relay |
| PUT | `/api/v1/relay` | `{"state": true}` or `false`; ends a running pulse *(changes)* |
| POST | `/api/v1/relay/pulse` | Switch to a state for a while, then back. Body optional: `{"state": false, "duration_ms": 2000}`; defaults are the opposite state (or, while a pulse runs, extending it) and the configured length; `duration_ms` is held to 500 to 3600000 *(changes)* |
| GET | `/api/v1/gps` | GPS Module: `{"channel": 0, "fix": true, "satellites": 9, "latitude": 50.771168, "longitude": 15.056328, "altitude": 374.2, "accuracy": 3.1, "time": 1792245600000}`; position, altitude (m above sea level) and accuracy (m) are `null` without a fix; 404 without a GPS Module |
| GET | `/api/v1/nfc` | TOWER NFC Tag: `{"channel": 0, "address": 8, "part": "NT3H2111", "url": "https://www.hardwario.com", "formatted": true}`; `url` is `null` when the tag holds none, and spaces, line breaks and other control characters in it are percent-encoded (`%20`, `%0A`), since anyone can rewrite a tag with a phone; 404 `no_nfc` without a tag |
| PUT | `/api/v1/nfc` | `{"url": "https://example.com"}`: write a URL that phones open when they touch the tag, at most 240 bytes; `https://` is added when the address has no scheme, and spaces and control characters are percent-encoded. Returns what the tag holds afterwards; a tag without NDEF format is formatted by the write *(changes)* |
| POST | `/api/v1/nfc/dashboard` | `{"host": "192.168.1.20", "metrics": ["temperature", "humidity"], "token": false}` or an empty body: write the link to the [dashboard for phones](#dashboard-for-phones), `http://<host>:<port>/?metrics=temperature,humidity#t=<read-only token>`, to the NFC Tag. Without `host` the address of the interface this computer reaches the network through is used; without `metrics` the link shows all values; `"token": false` leaves out `#t=…`. 400 when the API server does not allow network access, when `token` is false and *Dashboard without token* is off, when `host` is more than a host name or an IPv4 address, when `token` is false and `host` is not an IP address, a `.local` name or a computer name without a domain, for an unknown value or field, for a `channel` (`tower-bridge-cli` 1.2.0 to 1.2.2 sends one with `--channel`; `null` is accepted since 1.3.1), or when no address is found; otherwise it answers as `PUT /api/v1/nfc` *(changes)* |
| GET | `/metrics` | Prometheus text format |

Errors are JSON: `{"error": {"code": "…", "message": "…"}}`, also for a method
an endpoint does not accept (405 `method_not_allowed`) and a body over 2 MiB
(413).

The latest readings:

```json
{
  "ts": 1792245600000,
  "time": "2026-10-17T16:00:00+02:00",
  "stale": false,
  "readings": [
    { "ts": 1792245600000, "time": "…", "device": "ft260", "channel": 0,
      "temperature": 22.81, "humidity": 41.2, "illuminance": 318.5, "pressure": 100421.0, "altitude": 75.6 },
    { "ts": 1792245600000, "time": "…", "device": "ft260", "channel": 1,
      "temperature": 12.44, "humidity": 70.3, "illuminance": 9120.0, "pressure": 100433.0, "altitude": 74.6 }
  ]
}
```

`device` is always `ft260`: the bridge has no serial number to tell two apart.

The history has a series per channel: `channels` lists them (e.g. `[0, 1]`),
and each metric holds one `{"avg": [...], "min": [...], "max": [...]}` per
entry of `channels`, aligned with `t` (seconds). `sensor_ids` goes along with
`channels`: `null` for a channel's own series, the `sensor_id` for a further
sensor's, so a channel appears once more for each further sensor
(`"channels": [0, 0, 1], "sensor_ids": [null, "sht20-40", null]`). A series
without a value in a bucket has `null` there. Readings carry `co2`, `voc` and `eco2` too; they are `null`
without a TOWER CO2 Module, VOC-LP Tag or VOC Tag on that channel (`eco2` comes
from a VOC Tag only).

```sh
curl http://127.0.0.1:8180/api/v1/readings/latest
curl "http://127.0.0.1:8180/api/v1/readings.csv?from=2026-10-01T00:00:00Z&to=2026-10-02T00:00:00Z" -o day.csv
curl -X PATCH http://127.0.0.1:8180/api/v1/alerts/humidity \
     -H "Content-Type: application/json" -d '{"enabled": true, "min": 35, "max": 60}'
curl -X PUT http://127.0.0.1:8180/api/v1/relay \
     -H "Content-Type: application/json" -d '{"state": false}'
curl -X POST http://127.0.0.1:8180/api/v1/relay/pulse
```

The relay state is `null` until the relay has been switched: it is latching
and cannot be read back. `/metrics` exports a known state as
`tower_bridge_relay_state{channel="0"} 1` (`true`) or `0` (`false`).

Every reading in `/metrics` carries a `channel` label, for example
`tower_bridge_temperature_celsius{device="ft260",channel="1"} 12.44`, and a
further sensor's also a `sensor_id` label; alert gauges are labelled with the
metric, channel, `sensor_id` for a further sensor, and bound. CO₂, VOC and eCO₂ are
`tower_bridge_co2_ppm`, `tower_bridge_voc_ppb` and `tower_bridge_eco2_ppm`.

Prometheus scrape config:

```yaml
scrape_configs:
  - job_name: tower-bridge
    static_configs:
      - targets: ["127.0.0.1:8180"]
```

### Live events

`/api/v1/events` keeps the response open and sends
[Server-Sent Events](https://html.spec.whatwg.org/multipage/server-sent-events.html)
as things change, so a client does not have to poll. Each event's `data` is
JSON:

| Event | Data |
|---|---|
| `snapshot` | `{"device": …, "readings": […], "active_alerts": […], "relay": …, "nfc": …, "gps": …, "temperature_unit": "celsius"}`: the state at the start of the stream, readings without `time`, those of further sensors with their `sensor_id`; with the read-only token without `relay`, `nfc` and `gps` |
| `reading` | One new reading of a channel or of a further sensor (with its `sensor_id`), as in `/api/v1/readings/latest` but without `time` |
| `device` | The device state with its modules, as `device` in `/api/v1/status`; comes when a module is added or removed, or the bridge is lost or found |
| `alerts` | All active alerts (`[]` when none is active), whenever that list or an active alert's value changes, and after the alert rules change |
| `alert` | One alert as it triggers or recovers, as in `/api/v1/alerts/log` (not with the read-only token), with `notify` saying whether the app shows a notification for it |
| `relay` | The Relay Module as in `/api/v1/relay`, `null` when it is gone; comes when it is found or switched (not with the read-only token) |
| `nfc` | The NFC Tag as in `/api/v1/nfc`, `null` when it is gone; comes when it is found or its URL changes (not with the read-only token) |
| `gps` | The GPS Module as in `/api/v1/gps`, `null` when it is gone; comes when its fix or position changes (not with the read-only token) |

Every stream starts with a `snapshot`. The server keeps no history of events:
after a disconnect, connect again and the new `snapshot` brings the client up
to date; values measured in between are in `/api/v1/readings`. A client that
cannot keep up gets a new `snapshot` too, and the stream goes on. A comment
line (`:`) every 15 seconds keeps a quiet connection open.

At most 8 streams can be open at once, and at most 6 of them with the
read-only token, so the full token always gets one. Of those 6, at most 2 can
come from one address on the network. Another one gets 503
`too_many_streams`. The token is checked as for any other request; after
either token or *Dashboard without token* is changed, a stream ends at its
next event. It also ends when the server stops (the API turned off, or its
port or network access changed).

```sh
curl -N http://127.0.0.1:8180/api/v1/events
curl -N -H "Authorization: Bearer $TOKEN" http://192.168.1.20:8180/api/v1/events
```

```
event: snapshot
data: {"active_alerts":[],"device":{"status":"ready",…},"gps":null,"nfc":null,"readings":[…],"relay":null,"temperature_unit":"celsius"}

event: reading
data: {"ts":1792245610000,"device":"ft260","channel":0,"temperature":22.83,…}
```

## Dashboard for phones

`/` is a live, read-only dashboard for the web browser of a phone on the same
network: `http://192.168.1.20:8180/#t=<read-only token>`. Older links to `/d`
open the same page. The page and its files (`/`, `/d`, `/d/dashboard.js`,
`/d/dashboard.css`) need no token. The page removes the token after `#` from
the address once it opens, keeps it until the tab is closed and sends it only
as `Authorization: Bearer` with its requests to
`/api/v1/alerts`, `/api/v1/readings` and `/api/v1/events`. It shows the device
state, the latest values, a chart of each quantity over a chosen span and the
active alerts, in the phone's language and light or dark mode. With
`?metrics=temperature,humidity` after `/` it shows only those values. Each open
page holds one of the 6 event streams of the read-only token. The traffic is
plain HTTP: use it on a network you trust.

With *Dashboard without token* (`api.public_dashboard`) on, a link without
`#t=` works too: the page sends its requests without `Authorization`, and the
server answers them as for the read-only token, but only when the `Host` is
an IP address, a `.local` name or a computer name without a domain, so DNS
rebinding from a web page cannot reach them. Otherwise, and without the
setting, they get 401 and the page asks for the link from the NFC Tag.

## MCP server

The tools use friendly units (°C, %, lx, **hPa**, ppm, ppb):

| Tool | Description |
|---|---|
| `get_current_readings` | Latest values of each channel with the module that measured them, measurement time, active alerts |
| `get_history` | Averaged points and min/avg/max per channel for `hours` back or a `from`/`to` range |
| `get_alerts` | Alert limits, active alerts, recent events (with the channel) |
| `get_device_status` | Bridge status, the modules (`modules`, such as `{"i2c_channel": 0, "module": "LCD Module", "supported": false}`) and the sensors on each channel with their I²C addresses, interval, relay state, GPS position, the URL on the NFC Tag |
| `set_alert_threshold` | Change one metric's limits *(only with "Allow changes")* |
| `identify_device` | Blink the bridge LED *(only with "Allow changes")* |
| `set_relay` | Switch the Relay Module: `state` `true` or `false` *(only with "Allow changes")* |
| `pulse_relay` | Pulse the relay, optional `state` and `duration_ms` *(only with "Allow changes")* |

Supported protocol versions:
- `2026-07-28`: stateless; per-request `_meta`, `server/discover`, Streamable HTTP header validation.
- `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`: the older `initialize` handshake.

Turn on both *Enable API server* and *MCP server* in the settings.

### Claude Code, Cursor, VS Code (HTTP)

```sh
claude mcp add --transport http tower-bridge http://127.0.0.1:8180/mcp
```

Other clients: add an HTTP / Streamable HTTP MCP server with the URL
`http://127.0.0.1:8180/mcp`. With network access enabled, add the header
`Authorization: Bearer <token>`.

### Claude Desktop and other stdio clients

These clients start the server as a local process. The TOWER Bridge executable
acts as a bridge when started with `--mcp-stdio`. It needs the app running with
the API server enabled, and reads the token from the app's settings and the
port from `api-port.txt` in its data folder, which the app writes while its
server listens.
The settings page shows the exact snippet. On macOS:

```json
{
  "mcpServers": {
    "tower-bridge": {
      "command": "/Applications/TOWER Bridge.app/Contents/MacOS/tower-bridge",
      "args": ["--mcp-stdio"]
    }
  }
}
```

On Windows, use the path of the portable exe. On Linux, use the path of the
AppImage. If the app is not running, the tools say so instead of failing
silently.

`tower-bridge-cli mcp` does the same and suits a computer without the desktop
app, where `tower-bridge-cli run` is the service ([cli.md](cli.md)):

```json
{
  "mcpServers": {
    "tower-bridge": { "command": "tower-bridge-cli", "args": ["mcp"] }
  }
}
```

### Testing

```sh
npx @modelcontextprotocol/inspector --cli http://127.0.0.1:8180/mcp --transport http --method tools/list
```
