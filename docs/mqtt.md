# MQTT

TOWER Bridge publishes every reading to your MQTT broker, for example
Mosquitto or the one in Home Assistant. The app is a client: it connects to the
broker and publishes there; it does not run a broker itself. MQTT is off by
default; turn it on in **Settings → MQTT** or from the tray menu.

Every reading is published as a **retained** QoS 0 message, so a new
subscriber immediately gets the latest values. Relay commands are accepted on
`/set` and `/pulse` below the relay topic, and commands for the outputs of a
Sensor Module on `/set` below its topics (see below).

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

### Several sensors of one quantity on a channel

A channel can carry more than one sensor of the same quantity, for example a
Humidity Tag next to a Climate Module R2 on channel 0. Every sensor then also
publishes one level down, on a topic named by its part and I²C address:

| Topic | Payload | Sensor |
|---|---|---|
| `tower/humidity/0` | `41.0` | the channel's sensor, as before (here the Climate Module's) |
| `tower/humidity/0/sht30-45` | `41.0` | Climate Module R2 (SHT30 at 0x45) |
| `tower/humidity/0/sht20-40` | `48.7` | Humidity Tag (SHT20 at 0x40) |
| `tower/temperature/0/tmp112-48` | `22.94` | Temperature Tag (TMP112 at 0x48) |

The topics without a sensor stay as they were: one value per quantity and
channel, from the sensor the channel had before (a Climate Module first,
then the SHT30, TMP112 and SHT20). The sensor level names the part and
address, not the module, so it stays the same when the app names the module
differently (a Climate Module R1 or separate tags, see
[hardware.md](hardware.md#naming-the-modules)). Sensor ids are the part in
lower case and the address in hex: `sht30-45`, `sht30-44` (Humidity Tag R4),
`sht20-40`, `tmp112-48`, `tmp112-49`, `opt3001-44`, `opt3001-45`,
`mpl3115a2-60`, `lp8-4d` (CO2 Module), `sgpc3-58` (VOC-LP Tag).

Useful subscriptions: `tower/temperature/+` gets every channel's
temperature, `tower/temperature/0/+` every temperature sensor on channel 0,
`tower/+/1` everything on channel 1, `tower/#` everything.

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

With a TOWER Sensor Module connected, its outputs and input C are published on
the topics of its I²C channel (the one the module is on, `0` or `1`):

| Topic | Payload | Meaning |
|---|---|---|
| `tower/io/0/vdd` | `true` or `false` | The supply on terminal VDD; only for an R1.1, which alone can switch it |
| `tower/io/0/a` | `off`, `4k7` or `56r` | The pull-up of terminal A: none, 4.7 kΩ or 56 Ω |
| `tower/io/0/b` | `off`, `4k7` or `56r` | The same for terminal B |
| `tower/io/0/c` | `true` or `false` | Input C, `true` for logic 1 (high) |

All of them are retained. `c` is published only while *Read input C* is on
(off by default), the input can be read (an R1.1, with direct USB HID access,
see [linux.md](linux.md)) and its level has settled (two equal reads, 25 to
50 ms); otherwise it is cleared, so while the app runs the broker holds no
level that no longer applies. The state is live only: every change is
published, nothing is stored, and analog inputs and 1-Wire do not exist here
(the Bridge Module does not connect them, see
[hardware.md](hardware.md#tower-sensor-module)). The topics are cleared when
the module disappears or moves to another channel (`vdd` also when it is
swapped for an R1.0).

The topics stay on the broker when the app stops, as the relay's do: the
outputs keep their state (they are not a pulse), while `tower/status` says
`offline`. The app clears only topics it has published during its run, so a
retained `c` left by an earlier run is not cleared when this run has input C
off; clear it by hand with `mosquitto_pub -t tower/io/0/c -r -n`.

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

## Relay control

Turn on *Allow control of relay and outputs* in the MQTT settings (off by
default; it covers the Relay Module and the Sensor Module's outputs). Then:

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

## Sensor Module control

With the same setting on, the app also subscribes to the Sensor Module's
command topics (it does not subscribe at all while the setting is off):

| Topic | Payload | Effect |
|---|---|---|
| `tower/io/0/vdd/set` | `true` or `false` | Switch the supply on terminal VDD (R1.1 only) |
| `tower/io/0/a/set` | `off`, `4k7` or `56r` | Choose the pull-up of terminal A; any case |
| `tower/io/0/b/set` | `off`, `4k7` or `56r` | The same for terminal B |

- There is no `tower/io/0/c/set`: C is an input. A command there is ignored and
  logged.
- Use the channel the Sensor Module is on; commands for a channel without one
  are ignored.
- Choosing a pull-up replaces the other one of that terminal: a terminal never
  has both on.
- Commands published with the retain flag are ignored, as for the relay.
  Invalid values are ignored and logged.
- A `vdd` command for an R1.0 (no switch) is ignored with a warning that is
  logged at most once a minute; other commands of the same burst still run.
- Commands that arrive together are merged per channel: of several for one
  output the last wins, and the relay's last command wins, whatever its kind.

The new state is published back on the topics above.

## Examples

With the broker on `homeassistant.local`:

```sh
mosquitto_sub -h homeassistant.local -t 'tower/#' -v
mosquitto_sub -h homeassistant.local -t 'tower/temperature/+' -v
mosquitto_pub -h homeassistant.local -t tower/relay/0/set -m false
mosquitto_pub -h homeassistant.local -t tower/relay/0/pulse -m 2000
mosquitto_sub -h homeassistant.local -t 'tower/io/#' -v
mosquitto_pub -h homeassistant.local -t tower/io/0/a/set -m 56r
```

Node-RED: add an *mqtt in* node subscribed to `tower/#`.
