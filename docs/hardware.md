# Hardware reference

TOWER Bridge talks to the HARDWARIO **TOWER Bridge Module** over USB HID and
reads the sensors of the **TOWER Climate Module**, the TOWER sensor tags
(Humidity, Temperature, Lux Meter and Barometer Tag), the **TOWER CO2 Module**
and the VOC-LP Tag over I2C, on both channels of the bridge's I2C switch. It
also switches the **TOWER Relay Module**, reads the **TOWER GPS Module** and
writes the **TOWER NFC Tag**. The protocol was
ported from [hardwario/enmon](https://github.com/hardwario/enmon) (MIT) and the
Climate Module layout from
[hardwario/twr-sdk](https://github.com/hardwario/twr-sdk)
(`twr_module_climate.c`).

## Bridge Module (FTDI FT260)

| Item | Value |
|---|---|
| USB VID:PID | `0403:6030` |
| Interface | 0 (I2C); on Windows the path contains `&mi_00` |
| I2C clock | 100 kHz |
| LED | GPIOH, active high |
| I2C switch | address `0x70`, write `0x01` = channel 0, `0x02` = channel 1 |

All outgoing reports are 64 bytes, zero padded, report ID in byte 0 (Windows
requires the full length; macOS and Linux accept it).

### Initialisation

| Step | Report |
|---|---|
| Chip version | feature get `A0` |
| System status | feature get `A1` |
| 48 MHz clock | feature set `A1 01 02` |
| Enable I2C | feature set `A1 02 01` |
| UART off | feature set `A1 03 00` |
| I2C reset | feature set `A1 20` |
| 100 kHz | feature set `A1 22 64 00` |
| LED | feature set `B0 00 00 80 80` (on) / `B0 00 00 00 80` (off) |

### Transfers

- **Write** (output report): `[D0 + (len-1)/4, addr7, flag, len, data…]`,
  at most 60 data bytes. Flag `0x06` = START+STOP, `0x02` = START only (a
  repeated-start read follows).
- **Read request** (output report): `[C2, addr7, flag, len_lo, len_hi]`, flag
  `0x06` = START+STOP, `0x07` = repeated START+STOP. The data arrives as an input
  report `[D0 + (len-1)/4, len, data…]`.
- **Status** (feature get `C0`, byte 1):

  | Bit | Meaning |
  |---|---|
  | `0x01` | controller busy |
  | `0x02` | error |
  | `0x04` | address NACK |
  | `0x08` | data NACK |
  | `0x10` | arbitration lost |
  | `0x20` | controller idle |
  | `0x40` | bus busy |

  Poll every 10 ms until not busy. After a write without STOP the bus must stay
  busy; otherwise wait until the bus is free and the controller idle. Unlike
  enmon, the poll times out after 200 ms and resets the controller.

## Climate Module

| Revision | Temperature | Humidity | Light | Pressure |
|---|---|---|---|---|
| R1 | TMP112 `0x48` | SHT20 `0x40` | OPT3001 `0x44` | MPL3115A2 `0x60` |
| R2 | SHT30 `0x45` | SHT30 `0x45` | OPT3001 `0x44` | MPL3115A2 `0x60` |

## Sensor detection

Both switch channels are probed part by part (*Settings → I²C channels* can
limit this to one channel):

| Part | Address | Probe |
|---|---|---|
| OPT3001 | `0x44`, `0x45` (Lux Meter Tag) | device ID register `0x7F` reads `0x3001` |
| SHT30 | `0x45`, `0x44` (Humidity Tag R4), where no OPT3001 answered | soft reset `30 A2` acknowledged |
| SHT20 | `0x40` | soft reset `FE` acknowledged (not an HDC2080, whose register `0xFC` reads `0x4954`) |
| TMP112 | `0x48`, `0x49` (Temperature Tag) | configuration register `0x01` readable |
| MPL3115A2 | `0x60` | WHO_AM_I register `0x0C` reads `0xC4` |
| APDS-9960 (LCD Module) | `0x39` | ID register `0x92` reads `0xAB` (`0xA8` and `0x9C` are accepted too) |

Every address is probed, and every part found is measured: a Humidity Tag
next to a Climate Module R2, or a Lux Meter Tag at `0x45` next to one at
`0x44`, is a sensor of its own. The OPT3001 is probed first and by its ID at
`0x44` and `0x45`: an OPT3001 would also acknowledge the SHT30 soft reset.

The SHT humidity sensors are probed with command writes: a read probe would not
work, since the SHT3x NACKs reads when no measurement is pending.

Humidity Tag revisions (twr-sdk `twr_tag_humidity.c`): R1 HTS221 `0x5F` and
R2 HDC2080 `0x40`/`0x41` are not supported; R3 SHT20 `0x40` and R4 SHT30
`0x44` (or `0x45`) are.

Checked on real hardware: the Humidity Tag (SHT20), Lux Meter Tag (OPT3001)
and Barometer Tag (MPL3115A2) on channel 1 next to a Climate Module R1 on
channel 0 (1.0), and a Climate Module R2 with a Humidity Tag on channel 0
(2026-11-16, when the Humidity Tag was still left out: GitHub issue #2).

A part that fails three measurements in a row is taken as unplugged. Channels
are probed again every minute, so a tag plugged in later is found, and
**Rescan** probes right away.

### Naming the modules

The parts on a channel are put together into modules; within a module each
quantity has one part:

| Parts | Module | Temperature from |
|---|---|---|
| SHT30 at `0x45` with OPT3001 at `0x44` or MPL3115A2 | Climate Module R2 | SHT30 |
| SHT20 at `0x40`, TMP112 at `0x48`, OPT3001 at `0x44` and MPL3115A2, all four (see below) | Climate Module R1 | TMP112 |
| any other SHT20 or SHT30 | Humidity Tag | its own sensor |
| any other TMP112 | Temperature Tag | TMP112 |
| any other OPT3001 | Lux Meter Tag | |
| any other MPL3115A2 | Barometer Tag | |
| an APDS-9960 at `0x39` | LCD Module | light only; the LCD Module's buttons and LED are found by [their own detection](#tower-lcd-module) |

A Climate Module R1 has no part of its own to recognise it by: a Humidity,
Temperature, Lux Meter and Barometer Tag at their default addresses are the
same four chips at the same addresses. Decided on 2026-11-23 (GitHub issue
#2): the app names the parts a Climate Module R1 only when all four answer
(the module always has them all), and separate tags otherwise; a Humidity Tag
with a Temperature Tag is no longer taken for a Climate Module R1. Once
recognised, a module stays one while its SHT20 and TMP112 answer, so a light
sensor that stops for a while does not turn it into tags. All four tags
together on one channel still look like a Climate Module R1; *Settings →
Measurement → Climate Module R1 or tags* sets it per channel: *Automatic* (as
above), *Climate Module R1* (whenever the SHT20 and TMP112 answer) or
*Separate tags* (never a module). Series are named by part and address, not
by module, so a different name keeps the history.

### The channel's sensor and further sensors

The first module of a channel that measures a quantity is the channel's
**primary** source of it: a Climate Module first, then the tags with an
SHT30, a TMP112, an SHT20 (as the Climate Modules measure temperature),
then the others, each by address. Its values make the channel's reading, as
they did before every sensor was measured: the history, the MQTT topic
`tower/<metric>/<channel>`, the Prometheus series and the alerts of the
channel go on unchanged.

Every other module measuring the same quantity on the channel is a
**further** sensor with readings of its own, named by its part and address
(`sht20-40`): a history series, MQTT topics one level down
(`tower/humidity/0/sht20-40`), Prometheus series with `sensor` and `module`
labels, alerts, and rows of its own in the exports. Example, a Climate Module
R2 with a Humidity Tag and a Temperature Tag on channel 0 (the test setup of
2026-11-16):

| Quantity | Primary | Further |
|---|---|---|
| temperature | Climate Module R2 (`sht30-45`) | Temperature Tag (`tmp112-48`), Humidity Tag (`sht20-40`) |
| humidity | Climate Module R2 (`sht30-45`) | Humidity Tag (`sht20-40`) |
| illuminance | Climate Module R2 (`opt3001-44`) | |
| pressure | Climate Module R2 (`mpl3115a2-60`) | |

When the primary part stops answering for good, the next one takes over the
channel's values (as before).

### Two devices at one address

Some combinations put two devices at one address on one channel, and the bus
cannot keep them apart: both answer every read, and the open-drain bus ANDs
their bits, so the values come out garbled. Put the tag on the other
channel:

| On one channel | Shared address |
|---|---|
| Climate Module (R1, R2) and Lux Meter Tag | `0x44` (OPT3001) |
| Climate Module (R1, R2) and Barometer Tag | `0x60` (MPL3115A2) |
| Climate Module R1 and Humidity Tag R3 | `0x40` (SHT20) |
| Climate Module R1 and Temperature Tag | `0x48` (TMP112) |
| Climate Module R2 and a Humidity Tag R4 or Lux Meter Tag set to `0x45` | `0x45` |

Such a pair is found as one part (`toolbox i2c-identify` lists one chip),
and its values stay plausible while both sensors measure about the same: a
Climate Module R2 with a Lux Meter Tag read 415 lx in the room, with a
Barometer Tag about 1 hPa low. Covering either light sensor pulled the
reading down to 0 to 2 lx (tested on 2026-11-23). The app warns (Dashboard
banner, Bridge Module card, `tower-bridge-cli status`, the log, the API's
`warnings`) when a part's data point to a second device:

- SHT20 and SHT30: two checksum errors close together.
- OPT3001, MPL3115A2 and TMP112 (no checksum): the three lowest bits of the
  raw reading are all zero too often. A lone sensor's lowest bits are noise,
  all three zero in one reading of eight; two sensors read ANDed have each
  bit zero three times in four, all three in 42 % of the readings. Every
  changed reading with the three bits zero adds 3 to a score, any other
  takes 1 away, so the score falls below one zero in four and climbs above.
  From 72 the part is suspect, and it stays so until the score is back at
  48. A reading adds to the score only while the last 32 changed readings
  hold at least 12 different values: a steady reading that flips between
  two values would otherwise count one of them over and over.

  Measured on 2026-11-23 at a 2 s interval, 71 minutes each: 12 to 14.5 % of
  zeros alone (two barometers, two light sensors, a TMP112), 40 to 42 %
  with two barometers or two light sensors at one address. A pair is
  reported after about 150 changed readings: five to six minutes at 2 s,
  about an hour at the default 20 s. A steady temperature changes too
  rarely to be judged, so a TMP112 pair may go unnoticed (not tested: no
  Climate Module R1 at hand).

  The first version of this check counted the zeros among the last 90
  changed readings and took 22 or more for a pair. It reported the pairs
  after four minutes, but a lone sensor reaches 22 by chance in one window
  of 700, and a window was judged at every reading: the correct set-up
  warned five times in 70 minutes. On the same readings the score of a lone
  part never passed 23 of the 72; this version has not run on the hardware
  yet (TODO.md).
- A Climate Module's barometer whose die temperature is more than 6 °C off
  the module's thermometer (a Barometer Tag warmed in the hand).

Two suspicious cycles close together raise a warning from checksums or the
die temperature, and it stays until as many clean cycles made up for them
(at most 12). A part given up for its garbled checksums stays reported for
five minutes, in which the probe finds it again. A warning from the lowest
bits ends about 65 changed readings after the second device is gone (two
minutes at 2 s, about 20 at the default 20 s); **Rescan**, or unplugging the
bridge to move the tag, ends every warning at once. The table above stays
the rule: the detection is a safety net, not a way to use two parts at one
address.

### Measurement cycle

All conversions on a channel are started together and collected as they
finish, so a channel takes about one second (enmon: about 6.5 s). The channels
are measured one after the other, because the same addresses are used on both;
their readings share the cycle's timestamp.

| Time | Action |
|---|---|
| t0 | SHT30 `24 00` (R2) or TMP112 `01 E1 A0` + SHT20 `F5` (R1), or SHT20 `F3` alone (Humidity Tag); OPT3001 config `CA 10`; MPL3115A2 CTRL_REG1 `3A` |
| +100 ms | SHT30: read 6 bytes, check CRC-8 (poly `0x31`, init `0xFF`). TMP112: wait for OS bit, read reg 0. SHT20: read 3 bytes, check CRC (init `0x00`); after a temperature, trigger `F5` and read humidity about 30 ms later |
| +550 ms | MPL3115A2: wait for STATUS bit `0x04`, read 5 bytes from `0x01` |
| +880 ms | OPT3001: wait until mode = shutdown and conversion-ready, read reg 0 |

### Conversions

| Sensor | Formula |
|---|---|
| SHT30 | T = −45 + 175·raw/65535 °C; RH = 100·raw/65535 % |
| SHT20 | raw &= ~3; T = −46.85 + 175.72·raw/65536; RH = −6 + 125·raw/65536 |
| TMP112 | (i16 >> 4) · 0.0625 °C |
| OPT3001 | 0.01 · 2^(r >> 12) · (r & 0xFFF) lx |
| MPL3115A2 | (be24 >> 4) / 4 Pa |

Altitude is derived from pressure in software:
`h = 44330.77 · (1 − (p / p0)^0.190263)` with a configurable sea-level pressure
`p0` (default 1013.25 hPa).

## Relay Module

A latching relay (IM41, contacts 5 A / 12 V DC) switched by an H-bridge on a
TCA9534A I/O expander (schematic rev 1.5). Some modules carry a TCA9534
instead: same registers, base address `0x20` instead of `0x38`. The app looks
on both switch channels at `0x3B`, `0x3F`, `0x23` and `0x27`, on connect, on
*Rescan*, and every minute while no relay has been found.

| Pin | Net | Function |
|---|---|---|
| P0 | LED_1 | green LED, state `true` |
| P1 | LED_2 | red LED, state `false` |
| P4 | RELAY_F_H | high side, F direction (P-channel, active low) |
| P5 | RELAY_T_L | low side, T direction (N-channel, active high) |
| P6 | RELAY_T_H | high side, T direction (P-channel, active low) |
| P7 | RELAY_F_L | low side, F direction (N-channel, active high) |

The relay state is `true` for the T direction (as twr-sdk `true`) and `false`
for F, as verified on the module.

| Address | Strapping |
|---|---|
| `0x3B` (`0x23` on TCA9534) | default: A2 low (R6 0 Ω), A1 and A0 high |
| `0x3F` (`0x27` on TCA9534) | R3 fitted, R6 removed (A2 high) |

Registers: `0x01` output, `0x03` configuration (0 = output). Switching:

1. Output `0x50` plus the LED bit (all transistors off), configuration `0x00`.
   Repeated before every switch in case the module lost power.
2. Output `0x31` (`true`) or `0xC2` (`false`): coil pulse, LED updated.
3. After 20 ms, output `0x51` or `0x52` again (idle, LED kept).

Pulses are at least 300 ms apart so that C1 (220 µF, charged through 330 Ω)
can recharge. The contact position cannot be read back. The LED bits in the
output register tell the state after an app restart, as long as the module
stayed powered. After power-up the register reads `0xFF`, so the state shows as
unknown (`null`) until the relay is switched.

A timed pulse (dashboard *Pulse* button, REST, MCP, MQTT) moves the relay to
one state and back after 0.5 s to 1 h (default 2 s). The acquisition thread
times it and does not start a measurement cycle that would delay the return.
If the bridge is unplugged during a pulse, the relay stays switched over.

## TOWER NFC Tag

An NXP NT3H2111 (NTAG I²C plus, 1k) with its antenna (schematic rev 1.3). The
field detect output reaches the tag connector's INT pin through a transistor;
the app does not use it.

| Address | Where it comes from |
|---|---|
| `0x08` | HARDWARIO tags (as twr-sdk expects); verified on a real tag |
| `0x55` | the chip's factory default |

The address is stored in the chip (byte 0 of block 0), so it survives power
cycles. The app looks at both, on both switch channels, on connect, on
*Rescan* and every minute. A bare one-byte read does not find the chip, so
`i2c-scan` misses it; `toolbox nfc-scan` sets the memory pointer first and tries
every address.

Over I²C the memory is read and written in 16-byte blocks: write the block
number, STOP, then read 16 bytes (no repeated start). Writing a block takes
about 5 ms of EEPROM programming, during which the chip does not acknowledge.

| Block | Content |
|---|---|
| `0x00` | I²C address (reads back as the NXP ID `0x04`), serial number, static locks, capability container `E1 10 6D 00` |
| `0x01` to `0x37` | user memory: the NDEF message as a TLV, `03 <length> <message> FE` |
| `0x38` and up | dynamic locks and configuration |

The app never writes block 0 (a wrong byte there moves the chip to another
address or locks it for good) and nothing past the user memory. A URL is
written as one URI record (`D1 01 <length> 55 <prefix code> <rest>`, prefix
codes as in the NFC Forum URI record type, at most 240 bytes) and read back to
verify. A tag reads, for example: block 1 `03 12 D1 01 0E 55 02 62 69 67 63 6C
6F 77 6E 2E`, block 2 `63 6F 6D 2F FE`, which is `https://www.bigclown.com/`.

## TOWER CO2 Module

A Senseair LP8 (schematic rev 1.4) with its own supply, a storage capacitor
for the lamp, and a UART. The bridge reaches it through an NXP SC16IS740 I²C
UART at `0x4D` (13.56 MHz crystal, divisor 88: 9630 baud, close enough to the
LP8's 9600 8N2) and a TCA9534A at `0x38`. The app finds the module by the
expander's configuration register and the UART's scratchpad register, on both
channels, on connect, on *Rescan* and every minute.

The expander's output latch stays 0, so a pin switched to output pulls its
line low (on) and an input lets the pull-up switch it off:

| Pin | Function |
|---|---|
| P1 | capacitor charging |
| P2 | sensor supply VDD2 |
| P3 | sensor enable |
| P6 | SC16IS740 reset, active low |
| P7 | RDY from the LP8 (input) |

Configuration register values: `0xEE` idle, `0xE8` charging with VDD2 on,
`0xE0` the sensor enabled as well.

One measurement is one power cycle of the sensor:

1. Enable (`0xE0`), wait 150 ms, wait for RDY low (within 500 ms of power on).
2. Write the calculation control, the 23-byte sensor state from the previous
   measurement and the ambient pressure (0.1 hPa) to RAM `0x80`:
   `FE 41 00 80 1A <control> <state> <pressure> <crc>`. The LP8 answers
   `FE 41 81 E0`.
3. Wait for RDY high (within 1 s of power on), then read 44 bytes from `0x80`:
   `FE 44 00 80 2C 79 39`, 49 bytes back.
4. Back to `0xE8`: the sensor is off, the capacitor keeps charging.

The CRC is Modbus CRC-16, low byte first. Calculation control `0x10` starts
over (no state yet), `0x20` is the normal sequential measurement, `0x70` adds
an automatic baseline correction (ABC), which the host asks for every 8 days.
The reported value is the filtered, pressure compensated concentration
(`0xAA`), the one the datasheet states the accuracy for; the pressure comes
from a barometer on the same bridge, or the LP8's default 1012.4 hPa. A
measurement takes about 0.7 s, and measurements are at least 16 s apart, since
the residual heat of the lamp spoils the next one. Error bits in status 0
(`0xA7`) and status 1 (`0xA6`) that call for it make the app start over with
control `0x10`; a capacitor below its limit postpones the next measurement.

twr-sdk charges the capacitor for 5 s before every measurement and switches
everything off afterwards, as a battery device must. The bridge runs on USB,
so the app charges for a minute after start and then keeps charging, and a
measurement can begin at any time. The sensor state is stored in
`lp8-channel<N>.txt` in the data folder after every measurement and reused
after a restart if it is less than a week old, so the filters and the ABC
baseline carry on. The datasheet is "LP8 sensor module specifications and
integration guideline" v1.02.

## TOWER VOC-LP Tag

A Sensirion SGPC3 at `0x58` (schematic rev 1.0). The app reads its feature set
(`20 2F`, the tag answers `10 06`: product SGPC3, feature set 6), switches it
to ultra-low power (`20 9F 00 00`), starts the algorithm with
`init_preheat` (`20 AE`), and measures TVOC (`20 08`) every 30 s on a fixed
grid, as the algorithm expects in that mode. Every word carries a CRC-8
(polynomial 0x31, init 0xFF).

Before each measurement it sets the absolute humidity (`20 61`, g/m³ in 8.8
fixed point) from a thermometer and hygrometer on the same channel, or 0 to
switch the compensation off. The sensor reads 0 ppb while it preheats; the app
ignores zeros during the first five minutes. The baseline the sensor learns is
read every hour (`20 15`), stored in `sgpc3-channel<N>.txt`, and written back
(`20 1E`) after a restart if it is less than a week old.

twr-sdk measured every 30 s without leaving the default low-power mode, whose
algorithm expects a measurement every 2 s.

## TOWER GPS Module

A u-blox SAM-M8Q at `0x42` (schematic rev 1.2) and a TCA9534 at `0x21`:

| Pin | Function |
|---|---|
| P0 | receiver supply |
| P3 | red LED |
| P5 | green LED, lit while there is a fix |
| P7 | backup supply, kept on so the receiver finds a fix faster after a restart |

twr-sdk reads the NMEA stream the receiver sends on I²C by default. Over the
FT260 every transfer costs about 25 ms, so the app sends CFG-PRT to make the
receiver output only UBX on I²C, and polls one UBX-NAV-PVT every 5 s: fix,
position, altitude above sea level, horizontal accuracy, satellites and UTC
time in one 100-byte message. Register `0xFD` and `0xFE` hold the number of
bytes waiting, `0xFF` the stream, read in 60-byte chunks.

The address `0x21` is not unique to this module, so the app takes the
expander for a GPS Module only once the receiver answers at `0x42`: with the
acknowledgement of CFG-PRT (UBX ACK-ACK), or else its first NAV-PVT;
otherwise it puts the expander back to all inputs. After power-up the
receiver acknowledges within about a second but leaves NAV-PVT polls
unanswered for 10 s to more than 2 minutes (seen on a real module indoors), so
the module is shown as searching from the acknowledgement on.

## TOWER LCD Module

A TCA9534A at `0x3C` and an APDS-9960 at `0x39` (schematic rev 2.4). The
module sits on the TOWER I²C0 bus, which is channel 0 of the Bridge Module's
switch; the app looks on both channels, as for the Relay Module. The address
`0x3C` comes from A0 = A1 = GND and A2 = VDD; the `0x38` in the schematic is
out of date.

| Pin | Function | Level |
|---|---|---|
| P0 | backlight (BL+ through a P-channel MOSFET) | 1 = off |
| P1 | right button | input, reads 1 while pressed |
| P2 | DISP_ON of the display | 1 = display on |
| P3 | left button | input, reads 1 while pressed |
| P4 | LED, green | active low |
| P5 | LED, red | active low |
| P6 | LED, blue | active low |
| P7 | DISP_CS | 1 = display not selected |

What the Bridge Module reaches: the two buttons, the RGB LED and the
APDS-9960 (ambient light, proximity, gestures). The display (a Sharp
LS013B7DH03 memory LCD) and the backlight output are not usable: the display
is on SPI, which the Bridge Module does not connect. The app therefore keeps
DISP_ON low (a memory LCD needs its VCOM refreshed continuously, which only a
Core Module can do), the backlight off and DISP_CS high.

The six RGB LEDs share three colour lines, so they all show the same colour:
seven colours and off, with no brightness. The app writes the colour with the
output register `0xF1` with the colour's lines cleared (red `0xD1`, green
`0xE1`, blue `0xB1`, yellow `0xC1`, cyan `0xA1`, magenta `0x91`, white
`0x81`).

Blinking is timed by the app: 500 ms lit and 500 ms dark, switched by the
poll that falls on its time, so a blink starts lit. During a measurement a
poll waits for room in the cycle, so a phase can come a few hundred
milliseconds late. An active alert (with *Signal alerts with the LED* on)
makes the LED blink red over the colour that was set, which shows again when
the last alert is gone. The wanted colour is kept by the app, so it comes back
after a rescan, an unplugged and replugged module or a reset expander. The LED
is switched off as the program ends (also on SIGTERM); a program killed hard
leaves the expander as it was, so the LED keeps shining until the next start
sets the module up.

The expander's interrupt output is not connected to the Bridge Module, so the
buttons are polled: the input register is read about ten times a second.
A press is seen by one read (contact bounce is far shorter than the poll;
a garbled read is thrown away by the check of the output pins below). A
button let go within a second is a click, reported when it is let go; a button
still down after a second is a hold, reported once at that moment and followed
by no click. Only what the polls saw counts: a button let go after a gap
between polls (the search for modules) is a click, since no read saw it down
for a second. A button already down when the module is found reports nothing
until it has been let go. Each press is logged, stored in the `events` table
with the action set for it, and published on MQTT (`docs/mqtt.md`). The
APDS-9960's interrupt reaches the Bridge Module's FT260 through the I²C
switch (DIO8), and the buttons also pull the module's BOOT line (DIO11 on the
Bridge Module); neither is used.

Detection needs both chips. An expander at `0x3C` without an APDS-9960 at
`0x39` is not an LCD Module (an SSD1306 OLED display also answers at `0x3C`),
and nothing is written to it. `toolbox i2c-identify` names the pair
"APDS-9960 (LCD Module)" and "TCA9534A (LCD Module)". On detection the app
writes output `0xF1` (LEDs off, display off, backlight and DISP_CS high) and
then configuration `0x0A` (only P1 and P3 are inputs). The output pins must
read back what was written: two disagreeing reads in a row mean the module
lost power, and it is set up again; three polls in a row without an answer
drop it, and so do three set-ups in a row without a good read between (a
module that does not take the set-up, or a pin that never reads back).

Each poll costs the FT260 two transfers: selecting the channel (about 21 ms)
and a register read (about 33 ms), so roughly 54 ms (these are the transfer
times of the FT260 driver; not yet measured on a module). A very short tap
(under 100 ms) can fall between two polls, and button presses during the
once-a-minute search for modules, the start of a GPS Module or the search for
sensors can be missed.

Revisions 2.2 and 2.3 of the module are not verified: if they carry no
APDS-9960, the app does not find them.

### Light

The APDS-9960 is one more light sensor in the measurement cycle, named
`apds9960-39` like any other sensor (history, charts, alerts, exports, MQTT
`tower/illuminance/<channel>/apds9960-39`, REST, Prometheus). It is the
channel's light sensor where nothing else measures light. Where an OPT3001 is on the channel (a Climate
Module or a Lux Meter Tag), that stays the channel's light and the APDS-9960
is a further sensor, so a Lux Meter Tag plugged in later takes the role over
and the channel's chart jumps by the difference between the two sensors.

The ADC runs on its own (103 ms integration, gain 4x), so the cycle reads one
block of 28 bytes from `0x80` (the registers from ENABLE through BDATA) after
the wait the OPT3001 needs. Lux is worked out from the colour counts as
`y = -0.32466 R + 1.57837 G - 0.73191 B` (negative is 0), divided by the gain
and the integration time and scaled by a factor that the datasheet does not
give. **That factor (`LUX_FACTOR` in `sensors/apds9960.rs`) is an estimate
that has not been calibrated:** until it has been compared with an OPT3001
the values are of the right kind but not in true lux. A saturated reading
lowers the gain to 1x and gives no value in that cycle; a low reading at 1x
brings 4x back. Without a value (the first cycle after power-up, a saturated
reading, a hand over the sensor, see below) the line has a gap, not a frozen
value. A block with another ID, or without PON or AEN set (the sensor lost
power), is an error: the part is set up again, and given up after three in a
row, like any sensor.

### Gestures and proximity

Off by default; *Settings, LCD Module, Read gestures and proximity* turns the
gesture engine on. The app then writes the engine's configuration (WTIME
`0xEE`, CONFIG1 `0x60`, PPULSE `0x87`, CONFIG2 `0x01`, CONFIG3 `0`, GPENTH 40,
GEXTH 30, GCONF1 `0x40`, GCONF2 `0x26`, the four offsets 0, GPULSE `0xC9`,
GCONF3 `0`) and last switches on PON, PEN, GEN and WEN in ENABLE, each time by
reading the register and changing only those bits (the engines need PON, and
the light measurement that also sets it runs only in a measurement cycle).
AEN belongs to the light measurement, and turning the gestures off clears only
PEN, GEN and WEN.
GCONF2 sets a gesture gain of 2x, 100 mA and a 30.8 ms wait; 4x saturates on
the LCD Module. Once a minute ENABLE is read, and when GEN or PON is gone (the
sensor lost power) the configuration is written again.

The engine runs a gesture on its own whenever a hand is near. The app reads
GCONF4 and the two registers after it (GFLVL, GSTATUS) with one five-byte
read from `0xAB`, in the same poll as the buttons: every poll once a hand is
about, every second poll otherwise. A stay starts when GMODE is set or the
FIFO holds datasets, so a swipe that began and ended between two looks is
found too. While datasets wait, one chunk of them (at most 60 bytes, 15 of
the four-byte datasets U, D, L, R; the FIFO holds 32) is read per poll,
whatever GMODE says, so a full FIFO takes three polls and no poll gets long.
The datasets of the first two seconds of a stay are kept, later ones are read
and thrown away. When GMODE has been set for a second, the hand is **near**
and the FIFO is left alone; when GMODE falls, **far** follows. Otherwise the
stay ends when GMODE is clear and a look finds the FIFO empty (the end of a
movement is thus read before it is judged), and the gesture is judged: from
the first and the last dataset with all four channels over 30, the balance of
each pair, `(U - D) * 100 / (U + D)` and `(L - R) * 100 / (L + R)`, is
compared; the axis that changed more, by more than 20, gives the direction (a
hand crossing from the D side to the U side is up, from the L side to the R
side is right). Then the FIFO is cleared with GCONF4 = `0x04`, as it is when
the gestures are switched on (what an earlier run left in it is no gesture).
When the program ends, the LED goes dark first and then PEN, WEN and GEN are
cleared, so the sensor's IR pulses stop. GMODE is never written back: writing 1 to it forces the engine into a gesture. Which
direction the module calls up depends on how the chip sits on it; the constant
`GESTURE_ORIENTATION` in `lcd.rs` (quarter turns, now 0) is to be set when
tried on hardware, and nothing about the gestures has been tried there yet.

The gestures cost bus time: a five-byte register read (the transfer times of
the FT260 driver suggest about 33 ms, not measured) in every second poll, and
once a hand is about one in every poll plus at most one FIFO read. A poll that
has to wait for a measurement can delay a relay command by up to about 90 ms.
While a hand is over the sensor the light sensor shows no value. A movement
shorter than one dataset (about 30 ms) is not seen by the sensor at all.

## Diagnostics CLI

`tower-bridge-cli toolbox` validates hardware support without the desktop app
or the service; the everyday commands are described in [cli.md](cli.md).
`--channel`, `--backend` and `--trace` go before the tool:

```sh
cargo run -p tower-bridge-cli -- toolbox scan              # list bridges and interfaces
cargo run -p tower-bridge-cli -- toolbox --trace probe     # find the sensors, one cycle per channel, hex dump of every report
cargo run -p tower-bridge-cli -- toolbox i2c-scan          # addresses per channel and in front of the switch
cargo run -p tower-bridge-cli -- toolbox i2c-identify      # name the chips of the modules and tags on each channel (the LCD Module's two chips included)
cargo run -p tower-bridge-cli -- toolbox led on
cargo run -p tower-bridge-cli -- toolbox nfc-scan          # look for a TOWER NFC Tag at every address
cargo run -p tower-bridge-cli -- toolbox co2               # find the TOWER CO2 Module, charge for a minute, measure 3 times
cargo run -p tower-bridge-cli -- toolbox co2 --charge 5 --pressure 990 --state lp8.txt  # shorter charge, a pressure, a kept state
cargo run -p tower-bridge-cli -- toolbox voc               # find the VOC-LP Tag; a value every 30 s once it has preheated (up to 5 minutes)
cargo run -p tower-bridge-cli -- toolbox gps               # find the TOWER GPS Module and print every report for 30 s
cargo run -p tower-bridge-cli -- toolbox i2c-read 0x38 0x03 --len 1   # write a register, STOP, read
cargo run -p tower-bridge-cli -- toolbox --channel 1 i2c-write 0x38 0x03 0xff   # write bytes (channel 0 by default)
cargo run -p tower-bridge-cli -- relay true                # the Relay Module, through the service (see cli.md)
cargo run -p tower-bridge-cli -- nfc write hardwario.com   # a URL on the TOWER NFC Tag
```

`toolbox probe` prints the same lines as enmon (`@SENSOR: "Temperature",27.20`).
Add `--simulate` to use the simulated bridge.
