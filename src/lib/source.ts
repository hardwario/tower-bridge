import { fill, t } from "./i18n/index.svelte";
import type {
  DeviceInfo,
  DeviceState,
  GpsInfo,
  History,
  Metric,
  ModuleKind,
  NfcInfo,
  Reading,
  RelayInfo,
  SensorSource,
} from "./types";

/** Product names; they stay the same in every language. */
export const MODULE_NAMES: Record<ModuleKind, string> = {
  climate_module_r1: "Climate Module R1",
  climate_module_r2: "Climate Module R2",
  humidity_tag: "Humidity Tag",
  temperature_tag: "Temperature Tag",
  lux_meter_tag: "Lux Meter Tag",
  barometer_tag: "Barometer Tag",
  co2_module: "CO2 Module",
  voc_lp_tag: "VOC-LP Tag",
  voc_tag: "VOC Tag",
  lcd_module: "LCD Module",
  sensor_module: "Sensor Module",
};

/** Where a value comes from: module, bus, switch channel and sensor address. */
export interface Source {
  module: string;
  backend: DeviceInfo["backend"];
  channel: number;
  address: number;
  part: string;
}

export const hexAddress = (a: number) => `0x${a.toString(16).toUpperCase().padStart(2, "0")}`;

/** "I²C (chip FT260) → channel 0 → address 0x48 (chip TMP112)" */
export function sourcePath(s: Source): string {
  const c = t().common;
  const bus = s.backend === "hid" ? fill(c.chip, { name: "FT260" }) : "i2c-dev";
  const channel = fill(c.channel, { n: s.channel });
  const address = fill(c.address, { address: hexAddress(s.address) });
  return `I²C (${bus}) → ${channel} → ${address} (${fill(c.chip, { name: s.part })})`;
}

/** "TOWER Climate Module R1 · I²C (chip FT260) → channel 0 → address 0x48 (chip TMP112)" */
export function sourceText(s: Source): string {
  return `${s.module} · ${sourcePath(s)}`;
}

/** Sensor sources while the bridge works, otherwise none. */
export const sourcesOf = (device: DeviceState): SensorSource[] =>
  device.status === "ready" ? (device.sources ?? []) : [];

export function collisionText(s: SensorSource): string {
  return fill(t().banners.collisionBody, {
    module: MODULE_NAMES[s.module] ?? s.module,
    sensor: s.sensor,
    address: hexAddress(s.address),
    channel: s.channel,
    other: s.channel === 0 ? 1 : 0,
  });
}

function sourceOf(device: DeviceState, metric: Metric, channel: number, sensorId: string | null) {
  return sourcesOf(device).find(
    (x) => x.metric === metric && x.channel === channel && (x.sensor_id ?? null) === sensorId,
  );
}

/** The sensor measuring `metric` on `channel`. */
export function metricSource(
  device: DeviceState,
  metric: Metric,
  channel: number,
  sensorId: string | null = null,
): Source | null {
  if (device.status !== "ready") return null;
  const s = sourceOf(device, metric, channel, sensorId);
  if (!s) return null;
  return {
    module: productName(s.module),
    backend: device.device.backend,
    channel: s.channel,
    address: s.address,
    part: s.sensor,
  };
}

/** Names of the modules on each channel, in channel order. */
export function modulesByChannel(sources: SensorSource[]): { channel: number; names: string[] }[] {
  const out: { channel: number; names: string[] }[] = [];
  for (const s of [...sources].sort((a, b) => a.channel - b.channel)) {
    const name = MODULE_NAMES[s.module] ?? s.module;
    const entry = out.find((e) => e.channel === s.channel);
    if (!entry) out.push({ channel: s.channel, names: [name] });
    else if (!entry.names.includes(name)) entry.names.push(name);
  }
  return out;
}

/** A module by its full product name; the revision (a Humidity Tag's chip) apart, to be set smaller. */
export interface ModuleLine {
  channel: number;
  product: string;
  revision: string | null;
  unsupported?: boolean;
}

const PRODUCTS: Record<ModuleKind, Omit<ModuleLine, "channel">> = {
  climate_module_r1: { product: "TOWER Climate Module", revision: "R1" },
  climate_module_r2: { product: "TOWER Climate Module", revision: "R2" },
  humidity_tag: { product: "TOWER Humidity Tag", revision: null },
  temperature_tag: { product: "TOWER Temperature Tag", revision: null },
  lux_meter_tag: { product: "TOWER Lux Meter Tag", revision: null },
  barometer_tag: { product: "TOWER Barometer Tag", revision: null },
  co2_module: { product: "TOWER CO2 Module", revision: null },
  voc_lp_tag: { product: "TOWER VOC-LP Tag", revision: null },
  voc_tag: { product: "TOWER VOC Tag", revision: null },
  lcd_module: { product: "TOWER LCD Module", revision: null },
  sensor_module: { product: "TOWER Sensor Module", revision: null },
};

/** The full product name with its revision, e.g. "TOWER Climate Module R1". */
export function productName(kind: ModuleKind): string {
  const p = PRODUCTS[kind];
  return p ? (p.revision ? `${p.product} ${p.revision}` : p.product) : kind;
}

/** Product names of the modules that are not sensor sources. */
export const RELAY_PRODUCT = "TOWER Relay Module";
export const NFC_PRODUCT = "TOWER NFC Tag";
export const GPS_PRODUCT = "TOWER GPS Module";

/**
 * Every module once, by channel and A to Z within a channel (the user,
 * 2026-10-18). The Relay Module, NFC Tag and GPS Module measure nothing, so
 * they are not among the sources and come as arguments, as do the modules
 * found but not supported (in `modules`).
 */
export function moduleLines(
  sources: SensorSource[],
  relay: RelayInfo | null,
  nfc: NfcInfo | null = null,
  gps: GpsInfo | null = null,
  modules: DeviceInfo["modules"] = [],
): ModuleLine[] {
  const out: ModuleLine[] = [];
  for (const s of sources) {
    const p = PRODUCTS[s.module] ?? { product: s.module, revision: null };
    const revision = s.module === "humidity_tag" ? `(${s.sensor})` : p.revision;
    const line = { channel: s.channel, product: p.product, revision };
    if (!out.some((l) => l.channel === line.channel && l.product === line.product && l.revision === line.revision))
      out.push(line);
  }
  if (relay) out.push({ channel: relay.channel, product: RELAY_PRODUCT, revision: null });
  if (nfc) out.push({ channel: nfc.channel, product: NFC_PRODUCT, revision: null });
  if (gps) out.push({ channel: gps.channel, product: GPS_PRODUCT, revision: null });
  for (const m of modules.filter((m) => !m.supported))
    out.push({ channel: m.channel, product: PRODUCTS[m.module].product, revision: null, unsupported: true });
  return out.sort(
    (a, b) =>
      a.channel - b.channel || a.product.localeCompare(b.product) || (a.revision ?? "").localeCompare(b.revision ?? ""),
  );
}

/** "Climate Module R1 (channel 0), Humidity Tag, Lux Meter Tag (channel 1)" */
export function describeModules(sources: SensorSource[]): string {
  return modulesByChannel(sources)
    .map((e) => `${e.names.join(", ")} (${fill(t().common.channel, { n: e.channel })})`)
    .join(", ");
}

/**
 * Channels with `metric`: measured now, in the latest readings or with data
 * in one of the histories (pass the whole span as well as a zoomed window,
 * so a panel keeps its lines while zooming). Channel 0 when there is nothing
 * at all, so a panel still has its one line, unless `fallback` is off.
 */
export function metricChannels(
  device: DeviceState,
  metric: Metric,
  histories: History | null | (History | null)[],
  latest: Reading[],
  fallback = true,
): number[] {
  const set = new Set<number>();
  for (const s of sourcesOf(device)) if (s.metric === metric && !s.sensor_id) set.add(s.channel);
  for (const r of latest) if (r[metric] !== null && !r.sensor_id) set.add(r.channel);
  for (const h of Array.isArray(histories) ? histories : [histories]) {
    h?.channels.forEach((c, i) => {
      if (!h.sensor_ids?.[i] && h[metric][i]?.avg.some((v) => v !== null)) set.add(c);
    });
  }
  const list = [...set].sort((a, b) => a - b);
  return list.length || !fallback ? list : [0];
}

export function furtherSensors(
  device: DeviceState,
  metric: Metric,
  histories: History | null | (History | null)[],
  latest: Reading[],
): { channel: number; sensorId: string }[] {
  const out: { channel: number; sensorId: string }[] = [];
  const add = (channel: number, sensorId: string | null | undefined) => {
    if (sensorId && !out.some((f) => f.channel === channel && f.sensorId === sensorId)) out.push({ channel, sensorId });
  };
  for (const s of sourcesOf(device)) if (s.metric === metric) add(s.channel, s.sensor_id);
  for (const r of latest) if (r[metric] !== null) add(r.channel, r.sensor_id);
  for (const h of Array.isArray(histories) ? histories : [histories]) {
    h?.channels.forEach((c, i) => {
      if (h[metric][i]?.avg.some((v) => v !== null)) add(c, h.sensor_ids?.[i]);
    });
  }
  return out.sort((a, b) => a.channel - b.channel);
}

/**
 * Names for the lines of one panel, in the same order: the module, with the
 * channel ("Humidity Tag · channel 1") or the sensor id ("Temperature Tag ·
 * tmp112-49") when two lines would otherwise read the same.
 */
export function lineLabels(names: { channel: number; name: string; sensorId?: string | null }[]): string[] {
  return names.map((n) => {
    const twins = names.filter((x) => x !== n && x.name === n.name);
    const parts = [n.name];
    if (twins.some((x) => x.channel !== n.channel)) parts.push(fill(t().common.channel, { n: n.channel }));
    if (n.sensorId && twins.some((x) => x.channel === n.channel)) parts.push(n.sensorId);
    return parts.join(" · ");
  });
}

const KNOWN_KEY = "tower-bridge.known-sources";

/** The browser's storage; none in tests and the like. */
const storage = (): Storage | null => (typeof window === "undefined" ? null : window.localStorage);

/** The module last seen measuring each metric on each channel ("temperature:0") or further sensor ("temperature:0:sht20-40"). */
let known: Record<string, ModuleKind> = (() => {
  try {
    return JSON.parse(storage()?.getItem(KNOWN_KEY) ?? "{}");
  } catch {
    return {};
  }
})();

/** Remember which module measures what, so stored data keeps a name after it is unplugged. */
export function rememberSources(sources: SensorSource[]) {
  let changed = false;
  for (const s of sources) {
    const key = s.sensor_id ? `${s.metric}:${s.channel}:${s.sensor_id}` : `${s.metric}:${s.channel}`;
    if (known[key] !== s.module) {
      known = { ...known, [key]: s.module };
      changed = true;
    }
  }
  if (!changed) return;
  try {
    storage()?.setItem(KNOWN_KEY, JSON.stringify(known));
  } catch {
    // Private mode: names are remembered for this session only.
  }
}

/**
 * Which module measures `metric` on `channel`, e.g. "Humidity Tag"; for stored
 * data of a module unplugged since, "Climate Module R1 (disconnected)", or
 * "I²C channel 1 (disconnected)" when it was never seen here.
 */
export function channelName(
  device: DeviceState,
  metric: Metric,
  channel: number,
  sensorId: string | null = null,
): string {
  const s = sourceOf(device, metric, channel, sensorId);
  if (s) return MODULE_NAMES[s.module] ?? s.module;
  const gone = known[sensorId ? `${metric}:${channel}:${sensorId}` : `${metric}:${channel}`];
  const place = fill(t().overview.i2cChannel, { n: channel });
  const name = gone ? (MODULE_NAMES[gone] ?? gone) : sensorId ? `${place} · ${sensorId}` : place;
  return fill(t().chart.disconnected, { name });
}

/** `channelName`, told apart from the metric's other lines of the same name (see `lineLabels`). */
export function channelLabel(
  device: DeviceState,
  metric: Metric,
  channel: number,
  histories: History | null | (History | null)[] = null,
  sensorId: string | null = null,
): string {
  const lines: { channel: number; sensorId: string | null }[] = [
    ...metricChannels(device, metric, histories, [], false).map((c) => ({ channel: c, sensorId: null })),
    ...furtherSensors(device, metric, histories, []),
  ];
  let i = lines.findIndex((l) => l.channel === channel && l.sensorId === sensorId);
  if (i < 0) i = lines.push({ channel, sensorId }) - 1;
  return lineLabels(lines.map((l) => ({ ...l, name: channelName(device, metric, l.channel, l.sensorId) })))[i];
}

export function nfcSource(device: DeviceState, nfc: NfcInfo): Source | null {
  if (device.status !== "ready" && device.status !== "no_module") return null;
  return {
    module: NFC_PRODUCT,
    backend: device.device.backend,
    channel: nfc.channel,
    address: nfc.address,
    part: nfc.part,
  };
}

export function relaySource(device: DeviceState, relay: RelayInfo): Source | null {
  if (device.status !== "ready" && device.status !== "no_module") return null;
  return {
    module: RELAY_PRODUCT,
    backend: device.device.backend,
    channel: relay.channel,
    address: relay.address,
    // The expander's address tells which variant is fitted.
    part: relay.address >= 0x38 ? "TCA9534A" : "TCA9534",
  };
}

/** The GPS Module's receiver: a u-blox SAM-M8Q at 0x42 behind its expander. */
export function gpsSource(device: DeviceState, gps: GpsInfo): Source | null {
  if (device.status !== "ready" && device.status !== "no_module") return null;
  return {
    module: GPS_PRODUCT,
    backend: device.device.backend,
    channel: gps.channel,
    address: 0x42,
    part: "SAM-M8Q",
  };
}
