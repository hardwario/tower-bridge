import { describe, expect, it } from "vitest";
import { i18n } from "./i18n/index.svelte";
import {
  describeModules,
  lineLabel,
  lineLabels,
  lineName,
  metricLines,
  metricSource,
  moduleLines,
  modulesByChannel,
  productName,
  relaySource,
  rememberSources,
  sidebarModules,
  sourceText,
  tagRevision,
} from "./source";
import type { DeviceState, History } from "./types";

const ready: DeviceState = {
  status: "ready",
  device: { backend: "hid", serial: "SN", path: "p", chip: null, bridges_connected: 1 },
  sources: [
    {
      metric: "temperature",
      channel: 0,
      module: "climate_module_r1",
      sensor: "TMP112",
      address: 0x48,
      id: "x-48",
      primary: true,
    },
    {
      metric: "temperature",
      channel: 1,
      module: "humidity_tag",
      sensor: "SHT20",
      address: 0x40,
      id: "x-40",
      primary: true,
    },
    {
      metric: "illuminance",
      channel: 1,
      module: "lux_meter_tag",
      sensor: "OPT3001",
      address: 0x44,
      id: "x-44",
      primary: true,
    },
  ],
};

describe("data source", () => {
  it("reads from the module over the bus and channel to the address", () => {
    i18n.set("en");
    const s = metricSource(ready, "temperature", "0");
    expect(s && sourceText(s)).toBe(
      "TOWER Climate Module R1 · I²C (chip FT260) → channel 0 → address 0x48 (chip TMP112)",
    );
    i18n.set("cs");
    expect(s && sourceText(metricSource(ready, "temperature", "1")!)).toBe(
      "TOWER Humidity Tag R3 · I²C (čip FT260) → kanál 1 → adresa 0x40 (čip SHT20)",
    );
  });

  it("is unknown without a working module", () => {
    expect(metricSource({ status: "searching" }, "temperature", "0")).toBeNull();
    expect(metricSource(ready, "humidity", "0")).toBeNull();
  });

  it("lists the channels measuring a metric", () => {
    i18n.set("en");
    expect(metricLines(ready, "temperature", null, [])).toEqual(["0", "1"]);
    expect(metricLines(ready, "illuminance", null, [])).toEqual(["1"]);
    // Nothing known: one line on channel 0.
    expect(metricLines({ status: "searching" }, "pressure", null, [])).toEqual(["0"]);
    const history: History = {
      from: 0,
      to: 1,
      bucket_ms: 1,
      t: [0],
      channels: [0, 1],
      temperature: [],
      humidity: [],
      illuminance: [],
      pressure: [
        { avg: [null], min: [null], max: [null] },
        { avg: [1000], min: [1000], max: [1000] },
      ],
      co2: [],
      voc: [],
    };
    expect(metricLines({ status: "searching" }, "pressure", history, [])).toEqual(["1"]);
    expect(lineName(ready, "temperature", "1")).toBe("Humidity Tag");
    expect(lineName(ready, "pressure", "1")).toBe("I²C channel 1 (disconnected)");
    // A module seen before and unplugged since keeps its name for stored data.
    rememberSources([
      {
        metric: "pressure",
        channel: 1,
        module: "barometer_tag",
        sensor: "MPL3115A2",
        address: 0x60,
        id: "mpl3115a2-60",
        primary: true,
      },
    ]);
    expect(lineName(ready, "pressure", "1")).toBe("Barometer Tag (disconnected)");
  });

  it("describes the modules per channel", () => {
    i18n.set("en");
    expect(describeModules(ready.status === "ready" ? ready.sources : [])).toBe(
      "Climate Module R1 (channel 0), Humidity Tag, Lux Meter Tag (channel 1)",
    );
  });

  it("merges channels from sources, readings and histories", () => {
    const empty = { avg: [null], min: [null], max: [null] };
    const h = (channels: number[], pressure: (number | null)[][]): History => ({
      from: 0,
      to: 1,
      bucket_ms: 1,
      t: [0],
      channels,
      temperature: [],
      humidity: [],
      illuminance: [],
      pressure: pressure.map((avg) => ({ ...empty, avg })),
      co2: [],
      voc: [],
    });
    const span = h([0, 1], [[1000], [1010]]);
    const zoomed = h([0], [[1000]]);
    // A zoomed window without channel 1 keeps its line.
    expect(metricLines({ status: "searching" }, "pressure", [span, zoomed], [])).toEqual(["0", "1"]);
    const reading = {
      ts: 0,
      device: "SN",
      channel: 1,
      temperature: null,
      humidity: 40,
      illuminance: null,
      pressure: null,
      altitude: null,
      co2: null,
      voc: null,
    };
    expect(metricLines({ status: "searching" }, "humidity", null, [reading])).toEqual(["1"]);
    expect(metricLines({ status: "searching" }, "temperature", null, [reading])).toEqual(["0"]);
    expect(metricLines({ status: "searching" }, "temperature", null, [reading], false)).toEqual([]);
  });

  it("names the channel only when two lines read the same", () => {
    i18n.set("en");
    expect(
      lineLabels([
        { key: "0", name: "Climate Module R1" },
        { key: "1", name: "Humidity Tag" },
      ]),
    ).toEqual(["Climate Module R1", "Humidity Tag"]);
    expect(
      lineLabels([
        { key: "0", name: "Humidity Tag" },
        { key: "1", name: "Humidity Tag" },
      ]),
    ).toEqual(["Humidity Tag · channel 0", "Humidity Tag · channel 1"]);
    const twins: DeviceState = {
      status: "ready",
      device: { backend: "hid", serial: "SN", path: "p", chip: null, bridges_connected: 1 },
      sources: [0, 1].map((channel) => ({
        metric: "humidity",
        channel,
        module: "humidity_tag",
        sensor: "SHT20",
        address: 0x40,
        id: "x-40",
        primary: true,
      })),
    };
    expect(lineLabel(twins, "humidity", "1")).toBe("Humidity Tag · channel 1");
    expect(lineLabel(ready, "temperature", "1")).toBe("Humidity Tag");
  });

  it("lists each module once per channel", () => {
    const sources = ready.status === "ready" ? ready.sources : [];
    // The Humidity Tag measures two values: still listed once.
    const humidity = { ...sources[1], metric: "humidity" as const };
    expect(modulesByChannel([...sources, humidity])).toEqual([
      { channel: 0, names: ["Climate Module R1"] },
      { channel: 1, names: ["Humidity Tag", "Lux Meter Tag"] },
    ]);
  });

  it("tells the same tag on both channels apart by its channel", () => {
    i18n.set("en");
    const tag = (channel: number) => ({
      metric: "humidity" as const,
      channel,
      module: "humidity_tag" as const,
      sensor: "SHT20",
      address: 0x40,
      id: "x-40",
      primary: true,
    });
    const both: DeviceState = {
      status: "ready",
      device: { backend: "hid", serial: "SN", path: "p", chip: null, bridges_connected: 1 },
      sources: [tag(0), tag(1)],
    };
    expect(lineLabel(both, "humidity", "0")).toBe("Humidity Tag · channel 0");
    expect(lineLabel(both, "humidity", "1")).toBe("Humidity Tag · channel 1");
    expect(moduleLines([tag(0), tag(1)], null).map((l) => l.channel)).toEqual([0, 1]);
  });

  it("names a Humidity Tag by its revision, told by its chip", () => {
    expect(tagRevision("humidity_tag", "HTS221")).toBe("R1");
    expect(tagRevision("humidity_tag", "HDC2080")).toBe("R2");
    expect(tagRevision("humidity_tag", "SHT20")).toBe("R3");
    expect(tagRevision("humidity_tag", "SHT30")).toBe("R4");
    expect(tagRevision("humidity_tag", "constructor")).toBeNull();
    // Only a Humidity Tag has one; a Climate Module carries its own.
    expect(tagRevision("climate_module_r2", "SHT30")).toBeNull();
    expect(productName("humidity_tag", "HTS221")).toBe("TOWER Humidity Tag R1");
    expect(productName("humidity_tag")).toBe("TOWER Humidity Tag");
    expect(productName("climate_module_r2", "SHT30")).toBe("TOWER Climate Module R2");
  });

  it("lists two Humidity Tags of different revisions on a channel as two modules", () => {
    const tag = (sensor: string, address: number) => ({
      metric: "humidity" as const,
      channel: 0,
      module: "humidity_tag" as const,
      sensor,
      address,
      id: `${sensor.toLowerCase()}-${address.toString(16)}`,
      primary: true,
    });
    const lines = moduleLines([tag("SHT20", 0x40), tag("HDC2080", 0x41), tag("SHT20", 0x40)], null);
    expect(lines.map((l) => [l.product, l.revision])).toEqual([
      ["TOWER Humidity Tag", "R2"],
      ["TOWER Humidity Tag", "R3"],
    ]);
    // The short name, for the sidebar, keeps no revision.
    expect(lines.map((l) => l.short)).toEqual(["Humidity Tag", "Humidity Tag"]);
    const relay = { channel: 1, address: 0x3b, state: null, pulse_until: null };
    const others = moduleLines(ready.status === "ready" ? ready.sources : [], relay);
    expect(others.map((l) => l.short)).toEqual(["Climate Module R1", "Humidity Tag", "Lux Meter Tag", "Relay Module"]);
    expect(others[1]).toMatchObject({ product: "TOWER Humidity Tag", revision: "R3" });
  });

  it("lists a module once per channel in the sidebar, and gives the card unique keys", () => {
    const tag = (sensor: string, address: number) => ({
      metric: "humidity" as const,
      channel: 0,
      module: "humidity_tag" as const,
      sensor,
      address,
      id: `${sensor.toLowerCase()}-${address.toString(16)}`,
      primary: true,
    });
    const relay = { channel: 1, address: 0x3b, state: null, pulse_until: null };
    const lines = moduleLines([tag("SHT20", 0x40), tag("HDC2080", 0x41)], relay);
    // The keys of the Bridge Module card's list (Overview.svelte).
    const keys = lines.map((l) => `${l.channel}:${l.product}:${l.revision}`);
    expect(new Set(keys).size).toBe(keys.length);
    expect(sidebarModules(lines, "en")).toEqual([
      { key: "0:Humidity Tag", channel: 0, name: "Humidity Tag" },
      { key: "1:Relay Module", channel: 1, name: "Relay Module" },
    ]);
  });

  it("gives a further sensor on a channel a line of its own (GitHub issue #2)", () => {
    i18n.set("en");
    const src = (
      metric: "temperature" | "humidity",
      module: "climate_module_r2" | "humidity_tag",
      id: string,
      primary: boolean,
    ) => ({
      metric,
      channel: 0,
      module,
      sensor: id.split("-")[0].toUpperCase(),
      address: parseInt(id.split("-")[1], 16),
      id,
      primary,
    });
    const beside: DeviceState = {
      status: "ready",
      device: { backend: "hid", serial: "SN", path: "p", chip: null, bridges_connected: 1 },
      sources: [
        src("temperature", "climate_module_r2", "sht30-45", true),
        src("temperature", "humidity_tag", "sht20-40", false),
        src("humidity", "climate_module_r2", "sht30-45", true),
        src("humidity", "humidity_tag", "sht20-40", false),
      ],
    };
    expect(metricLines(beside, "humidity", null, [])).toEqual(["0", "0/sht20-40"]);
    expect(lineName(beside, "humidity", "0/sht20-40")).toBe("Humidity Tag");
    expect(metricSource(beside, "humidity", "0/sht20-40")?.address).toBe(0x40);
    // Seen once (the dashboard remembers every source it is told about), then unplugged.
    rememberSources(beside.status === "ready" ? beside.sources : []);
    expect(lineName({ status: "searching" }, "humidity", "0/sht20-40")).toBe("Humidity Tag (disconnected)");
    expect(lineName({ status: "searching" }, "humidity", "1/sht20-40")).toBe("I²C channel 1 · sht20-40 (disconnected)");
    // Two tags of a kind on one channel: told apart by their sensor.
    expect(
      lineLabels([
        { key: "0", name: "Lux Meter Tag" },
        { key: "0/opt3001-45", name: "Lux Meter Tag" },
      ]),
    ).toEqual(["Lux Meter Tag", "Lux Meter Tag · opt3001-45"]);
    const history: History = {
      from: 0,
      to: 1,
      bucket_ms: 1,
      t: [0],
      channels: [0, 0],
      sensors: [null, "sht20-40"],
      temperature: [],
      humidity: [
        { avg: [40], min: [40], max: [40] },
        { avg: [55], min: [55], max: [55] },
      ],
      illuminance: [],
      pressure: [],
      co2: [],
      voc: [],
    };
    expect(metricLines({ status: "searching" }, "humidity", history, [])).toEqual(["0", "0/sht20-40"]);
  });

  it("lists every module by its product name, the Relay Module included", () => {
    const sources = ready.status === "ready" ? ready.sources : [];
    const relay = (channel: number) => ({ channel, address: 0x3b, state: null, pulse_until: null });
    const humidity = { ...sources[1], metric: "humidity" as const };
    expect(moduleLines([...sources, humidity], relay(0))).toEqual([
      { channel: 0, product: "TOWER Climate Module", revision: "R1", short: "Climate Module R1" },
      { channel: 0, product: "TOWER Relay Module", revision: null, short: "Relay Module" },
      { channel: 1, product: "TOWER Humidity Tag", revision: "R3", short: "Humidity Tag" },
      { channel: 1, product: "TOWER Lux Meter Tag", revision: null, short: "Lux Meter Tag" },
    ]);
    // Alone on its channel, or with no sensors at all.
    expect(moduleLines(sources.slice(1), relay(0))[0]).toEqual({
      channel: 0,
      product: "TOWER Relay Module",
      revision: null,
      short: "Relay Module",
    });
    expect(moduleLines([], relay(1))).toEqual([
      { channel: 1, product: "TOWER Relay Module", revision: null, short: "Relay Module" },
    ]);
    expect(moduleLines(sources, null)).toHaveLength(3);
  });

  it("names the relay's expander from its address", () => {
    const relay = (address: number) => ({ channel: 0, address, state: null, pulse_until: null });
    expect(relaySource(ready, relay(0x3b))?.part).toBe("TCA9534A");
    expect(relaySource(ready, relay(0x23))?.part).toBe("TCA9534");
    expect(relaySource({ status: "searching" }, relay(0x3b))).toBeNull();
  });
});
