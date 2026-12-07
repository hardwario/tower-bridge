# MQTT

TOWER Bridge publishes every reading to your MQTT broker, for example
Mosquitto or the one in Home Assistant. The app is a client: it connects to the
broker and publishes there; it does not run a broker itself. MQTT is off by
default; turn it on in **Settings → MQTT** or from the tray menu.

Every reading is published as a **retained** QoS 0 message, so a new
subscriber immediately gets the latest values. Relay commands are accepted on
`/set` and `/pulse` below the relay topic (see below).

## Connection

| Setting | Meaning |
|---|---|
| Broker address | Host name or IP address, e.g. `homeassistant.local` |
| Port | 1883, or usually 8883 with TLS |
| TLS | Encrypted connection, checked against the system's root certificates |
| Username, Password | If the broker asks for a login |
| Client ID | How the broker tells the app apart; chosen once (`tower-bridge-` and 8 hex digits) |

- Settings take effect at once, without a restart.
- The app reconnects by itself when the broker goes away (after 1 s, then
  waiting longer up to 30 s) and publishes all current values again on every
  connect, since the broker may have lost them.
- `tower/status` says `online` while the app publishes and `offline` when it
  stops. The broker also sets `offline` (the app's last will) when the app
  vanishes without saying goodbye. Home Assistant can use it as the
  availability topic.
- The status under *Enable MQTT* shows whether the app is connected, and why
  not.

No broker yet? Mosquitto is a small install (`brew install mosquitto`,
`apt install mosquitto`, or the Windows installer from mosquitto.org); Home
Assistant has one as the *Mosquitto broker* add-on.

## Topics

Every reading is published under the *Topic prefix* setting (default `tower`).
The last level is the I²C channel of the Bridge Module the sensor is
connected to, `0` or `1`:

| Topic | Payload | Unit |
|---|---|---|
| `tower/temperature/0` | `23.46` | °C |
| `tower/humidity/0` | `45.2` | % |
| `tower/illuminance/0` | `320.5` | lx |
| `tower/pressure/0` | `98765.25` | Pa |
| `tower/altitude/0` | `312.4` | m |
| `tower/co2/0` | `612` | ppm (TOWER CO2 Module) |
| `tower/voc/0` | `74` | ppb TVOC (VOC-LP Tag) |

With sensors on both channels, for example a Climate Module on channel 0 and
the Humidity, Lux Meter and Barometer Tags on channel 1, the tags' values come
on `tower/temperature/1`, `tower/humidity/1` and so on. The channel is always
part of the topic, so topics do not change when a second sensor is plugged in.
Topics name what is measured, not the hardware: swapping a tag for a Climate
Module on the same channel keeps them.

A channel can carry more than one sensor of a quantity, for example a
Humidity Tag next to a Climate Module R2 on channel 0. The channel's topic
keeps the value of its first sensor, here the Climate Module's; each further
sensor publishes one level down, numbered from 1 among the further sensors of
that quantity on the channel:

| Topic | Payload | Sensor |
|---|---|---|
| `tower/temperature/0` | `22.81` | Climate Module R2 (SHT30 at 0x45) |
| `tower/temperature/0/1` | `23.40` | Temperature Tag (TMP112 at 0x48) |
| `tower/temperature/0/2` | `22.42` | Humidity Tag (SHT20 at 0x40) |
| `tower/humidity/0/1` | `44.1` | Humidity Tag (SHT20 at 0x40) |

The numbers follow a fixed order of the parts (SHT30, TMP112, SHT20, OPT3001,
MPL3115A2, then by address), not the order they were found in. They move when
a sensor earlier in that order is plugged in or removed: unplug the Temperature
Tag above and the Humidity Tag's temperature moves to `tower/temperature/0/1`.
A topic no longer published is cleared.

Useful subscriptions: `tower/temperature/+` gets every temperature,
`tower/+/1` everything on channel 1.

Payloads are plain numbers. Temperature is always published in °C regardless of
the display unit. The prefix may have several levels, e.g. `home/office/tower`.

With a TOWER Relay Module connected, its state is published on the topic of
its channel:

| Topic | Payload |
|---|---|
| `tower/relay/0` | `true`, `false` or `null` (unknown) |
| `tower/status` | `online` or `offline` (the app is publishing or not) |

The relay is latching and cannot be read back, so the state is `null` until
it has been switched. The topic is cleared when the module disappears.

With a TOWER GPS Module connected, its position is published as plain
numbers on the topics of its channel:

| Topic | Payload | Unit |
|---|---|---|
| `tower/gps/0/latitude` | `50.7711680` | degrees, WGS 84, north positive |
| `tower/gps/0/longitude` | `15.0563280` | degrees, east positive |
| `tower/gps/0/altitude` | `374.2` | m above sea level |
| `tower/gps/0/satellites` | `9` | satellites used |

The receiver is read every 5 s, and the topics are published again whenever
something changed. Without a fix only `satellites` is updated, and the position
keeps its last value. All four topics are cleared when the module disappears.

With a TOWER LCD Module connected, each press of its buttons is published once
on the topic of its channel, without the retain flag, so a new subscriber gets
no old presses:

| Topic | Payload |
|---|---|
| `tower/button/0/left` | `click` (a short press) or `hold` (1 s or longer) |
| `tower/button/0/right` | `click` or `hold` |

The LCD Module's light is the channel's illuminance or, next to an OPT3001, a
further sensor (`tower/illuminance/0/1`).

## Relay control

Turn on *Allow relay control* in the MQTT settings (off by default). Then:

| Topic | Payload | Effect |
|---|---|---|
| `tower/relay/0/set` | `true` or `false` | Switch the relay (ends a running pulse) |
| `tower/relay/0/pulse` | empty | Switch to the other state for the configured time (default 2 s), then back; while a pulse runs, extend it |
| `tower/relay/0/pulse` | `1500` | The same for 1500 ms |
| `tower/relay/0/pulse` | `true` or `false` | Pulse to that state (back to the other one afterwards) |
| `tower/relay/0/pulse` | `{"state": false, "duration_ms": 3000}` | Both fields are optional; `duration_ms` is held to 500 to 3600000 |

Use the channel the Relay Module is on; commands for a channel without a relay
are ignored. Pulses last 0.5 s to 1 h. Commands published with the retain flag
are ignored, so a stored command never fires later (for example after a prefix
change). Invalid commands, including JSON with unknown fields, are ignored and
logged.

## Examples

With the broker on `homeassistant.local`:

```sh
mosquitto_sub -h homeassistant.local -t 'tower/#' -v
mosquitto_sub -h homeassistant.local -t 'tower/temperature/+' -v
mosquitto_pub -h homeassistant.local -t tower/relay/0/set -m false
mosquitto_pub -h homeassistant.local -t tower/relay/0/pulse -m 2000
```

Node-RED: add an *mqtt in* node subscribed to `tower/#`.
