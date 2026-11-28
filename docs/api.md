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
| *Allow network access* on | Listens on all interfaces. Every request must carry the token. |
| *Allow changes* off (default) | Read-only. |
| *Allow changes* on | Clients may change alert limits, blink the bridge LED, look for the sensors again, switch the relay, set the outputs of the Sensor Module and write the URL on the NFC Tag (which phones then open). |

Send the token from the settings page as `Authorization: Bearer <token>`. A
request with a valid token is always accepted.

Requests without a token are accepted only if they come over loopback and their
`Host` header names `localhost`, `127.0.0.1` or `[::1]`, and their `Origin`, if
present, is an `http` or `https` page on one of those. That blocks web pages
from reaching the API through DNS rebinding or cross-site requests.

With network access on, the traffic is plain HTTP: anyone who can watch the
network sees the token and the readings, and with *Allow changes* on can
switch the relay, set the Sensor Module's outputs or rewrite the NFC Tag with
that token. Use it on a network you trust.

The server serves up to 64 connections at once, at most 16 of them from one
address on the network (local clients are not limited). It closes a
connection that waited 30 seconds for an answer: idle after its last
response, or with a request still not complete 30 seconds after its first
byte.

## REST API

Values are SI units: temperature °C, relative humidity %, illuminance lx,
pressure **Pa**, altitude m; CO₂ in ppm and TVOC in ppb. Timestamps and
durations are milliseconds (`_ms`).
JSON keys are lowercase with underscores (`bucket_ms`, `pulse_until`, …). Time parameters
accept Unix milliseconds or RFC 3339. The OpenAPI description is at
`/api/v1/openapi.json`.

Sensors can sit on I²C channel 0 and 1 of the Bridge Module, for example a
Climate Module on channel 0 and sensor tags on channel 1. Readings, sensors and
alerts carry their `channel`.

A channel can also carry several sensors of one quantity, for example a
Humidity Tag next to a Climate Module. The channel's reading keeps one value
per quantity, from the channel's primary sensor; every further sensor has
readings, history series and alerts of its own, with `sensor` set to its part
and I²C address (`sht20-40`). In the device state each source says whether it
is the channel's (`"primary": true`) and gives its `id`. A suspected second
device at one address (a Lux Meter Tag next to a Climate Module, both at
0x44) is listed in the device state's `warnings`
(`{"channel": 0, "address": 68, "sensor": "OPT3001", "module": "climate_module_r2", "kind": "address_collision"}`).

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/status` | App version, device state (with the channel, module, sensor and I²C address behind each value), the relay, the Sensor Module (`io`, an object or `null`), the NFC Tag (`nfc`), the MQTT connection (`mqtt`: `{"status": "connected", "address": "broker:1883"}`, or `disabled`, `connecting` with the last `error`, `error` with a `message`), `sample_interval_ms`, last reading time, active alerts, whether `mcp` and `allow_control` are on |
| GET | `/api/v1/readings/latest` | Latest reading of each channel, each followed by those of its further sensors (with `sensor`); `stale: true` while the bridge is disconnected; 404 `no_data` before the first measurement |
| GET | `/api/v1/readings?hours=24&max_points=500` | Averaged history (`from`, `to` also accepted), columnar like the dashboard charts |
| GET | `/api/v1/readings.csv?from=…&to=…` | Individual readings as CSV, one row per measurement and channel and one per further sensor, as the app exports them: the temperature in the unit of the settings (`temperature_c` or `temperature_f`), pressure in hPa; the headers name the units; the last two columns are `sensor` (empty for a channel's row) and `source` (the modules that measured the row) |
| GET | `/api/v1/alerts` | Alert rules and active alerts |
| GET | `/api/v1/alerts/log?limit=50` | Recent alert events |
| GET | `/api/v1/alerts/{metric}` | One rule (`temperature`, `humidity`, `illuminance`, `pressure`, `co2`, `voc`) |
| PATCH / PUT | `/api/v1/alerts/{metric}` | Update fields of a rule: `enabled`, `min`, `max`, `hysteresis`, `cooldown_ms`, `notify_recovery`, in SI units (pressure in Pa), e.g. `{"enabled": true, "max": 26}` *(changes)* |
| POST | `/api/v1/device/identify` | Blink the bridge LED *(changes)* |
| POST | `/api/v1/device/rescan` | Look for the sensors again *(changes)* |
| GET | `/api/v1/relay` | Relay Module state: `{"state": true, "channel": 0, "address": 59, "pulse_until": null}`; `state` is `true`, `false` or `null` (unknown); 404 without a relay |
| PUT | `/api/v1/relay` | `{"state": true}` or `false`; ends a running pulse *(changes)* |
| POST | `/api/v1/relay/pulse` | Switch to a state for a while, then back. Body optional: `{"state": false, "duration_ms": 2000}`; defaults are the opposite state (or, while a pulse runs, extending it) and the configured length; `duration_ms` is held to 500 to 3600000 *(changes)* |
| GET | `/api/v1/io` | TOWER Sensor Module: `{"channel": 0, "address": 62, "revision": "r1_1", "vdd": false, "a": "off", "b": "56r", "c": null, "c_status": "disabled"}` (fields below); live state, never stored; 404 `no_sensor_module` without a Sensor Module |
| PUT | `/api/v1/io` | Any of `{"vdd": true, "a": "4k7", "b": "off"}`: switch the supply on terminal VDD (R1.1 only) and the pull-up of terminal A and of B; what is left out stays. Returns the new state; errors below *(changes)* |
| GET | `/api/v1/gps` | GPS Module: `{"channel": 0, "fix": true, "satellites": 9, "latitude": 50.771168, "longitude": 15.056328, "altitude": 374.2, "accuracy": 3.1, "time": 1792245600000}`; position, altitude (m above sea level) and accuracy (m) are `null` without a fix; 404 without a GPS Module |
| GET | `/api/v1/nfc` | TOWER NFC Tag: `{"channel": 0, "address": 8, "part": "NT3H2111", "url": "https://www.hardwario.com", "formatted": true}`; `url` is `null` when the tag holds none, and spaces, line breaks and other control characters in it are percent-encoded (`%20`, `%0A`), since anyone can rewrite a tag with a phone; 404 `no_nfc` without a tag |
| PUT | `/api/v1/nfc` | `{"url": "https://example.com"}`: write a URL that phones open when they touch the tag, at most 240 bytes; `https://` is added when the address has no scheme, and spaces and control characters are percent-encoded. Returns what the tag holds afterwards; 409 `not_formatted` when the tag is not NDEF formatted (format it with a phone app, for example NXP TagWriter) *(changes)* |
| GET | `/metrics` | Prometheus text format |

`GET /` and `/api/v1` list the endpoints (`status`, `latest`, `relay`, `io`, …) and whether `allow_control` is on.

Errors are JSON: `{"error": {"code": "…", "message": "…"}}`.

The latest readings:

```json
{
  "ts": 1792245600000,
  "time": "2026-10-17T16:00:00+02:00",
  "stale": false,
  "readings": [
    { "ts": 1792245600000, "time": "…", "device": "ft260", "channel": 0,
      "temperature": 22.81, "humidity": 41.2, "illuminance": 318.5, "pressure": 100421.0, "altitude": 75.6 },
    { "ts": 1792245600000, "time": "…", "device": "ft260", "channel": 0, "sensor": "sht20-40",
      "temperature": 24.2, "humidity": 36.7, "illuminance": null, "pressure": null, "altitude": null },
    { "ts": 1792245600000, "time": "…", "device": "ft260", "channel": 1,
      "temperature": 12.44, "humidity": 70.3, "illuminance": 9120.0, "pressure": 100433.0, "altitude": 74.6 }
  ]
}
```

`device` is always `ft260`: the bridge has no serial number to tell two apart.

The history has a series per channel and further sensor: `channels` and
`sensors` list them side by side (e.g. `[0, 0, 1]` and
`[null, "sht20-40", null]`; `null` is a channel's own series), and each metric
holds one `{"avg": [...], "min": [...], "max": [...]}` per entry, aligned with
`t` (seconds). A series without a value in a bucket has `null` there. Readings carry `co2` and `voc` too; they are `null`
without a TOWER CO2 Module or VOC-LP Tag on that channel.

```sh
curl http://127.0.0.1:8180/api/v1/readings/latest
curl "http://127.0.0.1:8180/api/v1/readings.csv?from=2026-10-01T00:00:00Z&to=2026-10-02T00:00:00Z" -o day.csv
curl -X PATCH http://127.0.0.1:8180/api/v1/alerts/humidity \
     -H "Content-Type: application/json" -d '{"enabled": true, "min": 35, "max": 60}'
curl -X PUT http://127.0.0.1:8180/api/v1/relay \
     -H "Content-Type: application/json" -d '{"state": false}'
curl -X POST http://127.0.0.1:8180/api/v1/relay/pulse
curl -X PUT http://127.0.0.1:8180/api/v1/io \
     -H "Content-Type: application/json" -d '{"vdd": true, "a": "4k7"}'
```

The relay state is `null` until the relay has been switched: it is latching
and cannot be read back. `/metrics` exports a known state as
`tower_bridge_relay_state{channel="0"} 1` (`true`) or `0` (`false`).

The Sensor Module (`io`, in `/api/v1/status` too) reports where it is
(`channel`, `address` 62 = `0x3E`) and:

| Field | Value |
|---|---|
| `revision` | `r1_0` or `r1_1` |
| `vdd` | The supply on terminal VDD: `true` or `false`; `null` on an R1.0, which cannot switch it |
| `a`, `b` | The pull-up of terminal A and B: `off`, `4k7` (4.7 kΩ) or `56r` (56 Ω); never both resistors of one terminal |
| `c` | Input C: `true` high, `false` low; `null` unless `c_status` is `ok` |
| `c_status` | `disabled` (*Read input C*, `io.read_input_c`, is off, the default), `not_available` (an R1.0 has no terminal C), `unsupported` (the bridge's GPIO cannot be read: Linux with the kernel's `hid_ft260` driver, see [linux.md](linux.md)) or `ok`; `ok` with `c` `null` means the level has not settled yet (two equal reads, 25 to 50 ms) |

Only the outputs and input C exist in the API. The analog inputs, 1-Wire and
reading terminals A and B need a Core Module, since the Bridge Module does not
connect them ([hardware.md](hardware.md#tower-sensor-module)). A `PUT` to
`/api/v1/io` needs at least one of `vdd` (`true` or `false`), `a` and `b`
(`"off"`, `"4k7"`, `"56r"`, in any case, surrounding spaces ignored); `null`
counts as not given. It answers:

| Status | Code | When |
|---|---|---|
| 200 | | The new state |
| 400 | `bad_request` | An empty body, an unknown field, a value that does not fit, or `c` (it is an input and can only be read); also a body that is not JSON. As for `/nfc` and `/relay`, a request without a JSON `Content-Type` is 415 and one that is too large 413, with the same code |
| 403 | `control_disabled` | *Allow changes* is off (checked before the body) |
| 404 | `no_sensor_module` | No Sensor Module is connected |
| 409 | `no_vdd_switch` | `vdd` on an R1.0: the whole request is refused, nothing is switched (a module swapped for an R1.0 between the check and the switch gives 400 `bad_request`) |
| 503 | `unavailable` | The bridge is not connected, as for the relay |

The OpenAPI schema `IoChange` does not say that `null` is accepted (the
relay's `state` does not either). The outputs are static: they stay as set
when the app stops, and nothing about the module is stored.

`/metrics` exports the Sensor Module as
`tower_bridge_io_vdd{channel="0"}` (1 on, 0 off; not on an R1.0),
`tower_bridge_io_pull_up{channel="0",terminal="a",pull_up="4k7"}` (a state
set: 1 for the pull-up in use and 0 for the other two, for terminals `a` and
`b`) and `tower_bridge_io_input{channel="0",terminal="c"}` (1 high, 0 low;
only while input C is read and has a level).

Every reading in `/metrics` carries a `channel` label, for example
`tower_bridge_temperature_celsius{device="ft260",channel="1"} 12.44`; a
further sensor's also `sensor` and `module`, for example
`tower_bridge_relative_humidity_percent{device="ft260",channel="0",sensor="sht20-40",module="Humidity Tag"} 36.7`
(the channel's own series keep their labels as they were). Alert gauges are
labelled with the metric, channel (and further sensor) and bound. CO₂ and VOC are
`tower_bridge_co2_ppm` and `tower_bridge_voc_ppb`.

Prometheus scrape config:

```yaml
scrape_configs:
  - job_name: tower-bridge
    static_configs:
      - targets: ["127.0.0.1:8180"]
```

## MCP server

The tools use friendly units (°C, %, lx, **hPa**, ppm, ppb):

| Tool | Description |
|---|---|
| `get_current_readings` | Latest values of each channel and further sensor (`sensor`) with the module that measured them (`source`), measurement time, active alerts |
| `get_history` | Averaged points and min/avg/max per channel and further sensor for `hours` back or a `from`/`to` range |
| `get_alerts` | Alert limits, active alerts, recent events (with the channel) |
| `get_device_status` | Bridge status, the modules and sensors on each channel with their I²C addresses (`sensor_id`, `primary`), suspected address collisions (`warnings`), interval, relay state, the Sensor Module (`io`: `i2c_channel`, `i2c_address`, `revision`, `vdd`, `a`, `b`, `c`, `c_status`; `null` without one), GPS position, the URL on the NFC Tag |
| `set_alert_threshold` | Change one metric's limits *(only with "Allow changes")* |
| `identify_device` | Blink the bridge LED *(only with "Allow changes")* |
| `set_relay` | Switch the Relay Module: `state` `true` or `false` *(only with "Allow changes")* |
| `pulse_relay` | Pulse the relay, optional `state` and `duration_ms` *(only with "Allow changes")* |
| `set_io` | Set the Sensor Module's outputs: `vdd` (`true` or `false`, R1.1 only), `a` and `b` (`off`, `4k7` or `56r`), at least one; the rest stays *(only with "Allow changes")* |

`set_io` takes `null` as not given and the pull-ups in any case, as the REST
endpoint does, and answers with the state afterwards in the shape of `io` in
`get_device_status`. Its description tells the assistant that the analog
inputs, 1-Wire and reading terminals A and B are not available through the
Bridge Module. MCP writes `revision` as the label (`"R1.1"`) and the address
as `"0x3E"`, where REST has `r1_1` and the number 62.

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
the API server enabled, and reads the port and token from the app's settings.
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
