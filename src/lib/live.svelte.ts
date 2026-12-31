import { api, errorMessage, on } from "./api";
import { i18n, resolveLang } from "./i18n/index.svelte";
import { rememberSources } from "./source";
import { theme } from "./theme.svelte";
import type {
  ActiveAlert,
  AlertEvent,
  ApiState,
  AppInfo,
  DeviceState,
  GpsInfo,
  MqttState,
  NfcInfo,
  Reading,
  RelayInfo,
  RemoteBridge,
  SensorSource,
  Settings,
  UpdateState,
} from "./types";

function selectedRemote(s: Settings | null): RemoteBridge | undefined {
  const b = s?.bridge;
  return b?.selected ? b.remotes.find((r) => r.name === b.selected) : undefined;
}

// A rename changes nothing, as in the backend's `source_changed`.
function sourceOf(s: Settings | null): string {
  const r = selectedRemote(s);
  return r ? `${r.address.trim()} ${r.token.trim()}` : "";
}

/** App state mirrored from the backend and kept current by events. */
class Live {
  ready = $state(false);
  device = $state<DeviceState>({ status: "searching" });
  relay = $state<RelayInfo | null>(null);
  nfc = $state<NfcInfo | null>(null);
  gps = $state<GpsInfo | null>(null);
  /** The latest reading of each I²C channel, in channel order. */
  latest = $state<Reading[]>([]);
  settings = $state<Settings | null>(null);
  openAtLogin = $state(false);
  mqtt = $state<MqttState>({ status: "disabled" });
  api = $state<ApiState>({ status: "disabled" });
  activeAlerts = $state<ActiveAlert[]>([]);
  app = $state<AppInfo | null>(null);
  update = $state<UpdateState>({ checking: false, available: null, last_check: null, error: null });
  /** Why the last settings save failed, until the next one works. */
  saveError = $state<string | null>(null);
  /** Saves sent and not answered yet; their events and replies are older
      than what the page shows. */
  private pending = 0;
  /** The last settings event received while a save was under way. */
  private held: Settings | null = null;
  private saving: Promise<void> = Promise.resolve();
  // Until the new bridge's device state, readings of the old one may still arrive.
  private switching = false;
  /** Alert events received during this session, newest first. */
  alertEvents = $state<AlertEvent[]>([]);
  /** Incremented on every reading so views can refresh. */
  tick = $state(0);
  /** The source the backend follows: the views ask it for history only once it has changed. */
  source = $state("");

  async init(): Promise<void> {
    // State that changed by event while the snapshot was on its way is newer
    // than the snapshot (these events come only on change).
    const fresh = new Set<string>();
    await Promise.all([
      on("reading", (r) => this.pushReading(r)),
      on("device-state", (d) => {
        fresh.add("device");
        this.setDevice(d);
      }),
      on("relay-state", (r) => {
        fresh.add("relay");
        this.relay = r;
      }),
      on("nfc-state", (n) => {
        fresh.add("nfc");
        this.nfc = n;
      }),
      on("gps-state", (g) => {
        fresh.add("gps");
        this.gps = g;
      }),
      on("settings-changed", (s) => {
        fresh.add("settings");
        // An echo of a save still under way would undo later changes.
        if (this.pending === 0) this.setSettings(s);
        else this.held = s;
      }),
      on("open-at-login-changed", (v) => {
        fresh.add("login");
        this.openAtLogin = v;
      }),
      on("alerts-active", (a) => {
        fresh.add("alerts");
        this.activeAlerts = a;
      }),
      on("alert", (e) => (this.alertEvents = [e, ...this.alertEvents].slice(0, 100))),
      on("mqtt-state", (m) => {
        fresh.add("mqtt");
        this.mqtt = m;
      }),
      on("api-state", (a) => {
        fresh.add("api");
        this.api = a;
      }),
      on("update-state", (u) => {
        fresh.add("update");
        this.update = u;
      }),
    ]);
    const s = await api.snapshot();
    if (!fresh.has("device")) this.setDevice(s.device);
    if (!fresh.has("relay")) this.relay = s.relay;
    if (!fresh.has("nfc")) this.nfc = s.nfc ?? null;
    if (!fresh.has("gps")) this.gps = s.gps ?? null;
    this.app = s.app;
    if (!fresh.has("settings") || !this.settings) this.setSettings(s.settings);
    if (!fresh.has("login")) this.openAtLogin = s.open_at_login;
    if (!fresh.has("mqtt")) this.mqtt = s.mqtt;
    if (!fresh.has("api")) this.api = s.api;
    if (!fresh.has("alerts")) this.activeAlerts = s.active_alerts;
    if (!fresh.has("update") && s.update) this.update = s.update;
    for (const r of s.latest ?? []) this.pushReading(r, true);
    this.ready = true;
  }

  /** Store settings and apply theme and language right away. */
  private setSettings(s: Settings, saved = true) {
    // Another bridge: its readings may carry older times than the last one's.
    if (this.settings && sourceOf(this.settings) !== sourceOf(s)) {
      this.latest = [];
      this.alertEvents = [];
      this.switching = true;
    }
    this.settings = s;
    if (saved) this.source = sourceOf(s);
    theme.apply(s.theme);
    i18n.set(resolveLang(s.language, this.app?.system_language));
    i18n.dateFormat = s.date_format ?? "auto";
    i18n.timeFormat = s.time_format ?? "auto";
    i18n.decimal = s.decimal_separator ?? "auto";
  }

  /** A channel without sensors has no current values any more (as in the backend). */
  private setDevice(d: DeviceState) {
    this.switching = false;
    this.device = d;
    if (d.status === "ready") {
      this.latest = pruneLatest(this.latest, d.sources);
      rememberSources(d.sources);
    }
  }

  private pushReading(r: Reading, snapshot = false) {
    if (this.switching) return;
    const merged = mergeReading(this.latest, r, snapshot);
    if (merged === this.latest) return;
    this.latest = merged;
    this.tick++;
  }

  /**
   * Persist settings: shown at once, saved one after another. Each save
   * sends what the page shows then, so quick changes in a row all arrive;
   * only the reply to the last one replaces the page's settings. When the
   * last one fails, the page puts back what the backend has and says why.
   */
  async save(mutate: (s: Settings) => void): Promise<void> {
    if (!this.settings) return;
    const next = structuredClone($state.snapshot(this.settings)) as Settings;
    mutate(next);
    this.setSettings(next, false);
    this.pending++;
    const run = this.saving.then(async () => {
      try {
        this.held = null;
        const saved = await api.saveSettings(structuredClone($state.snapshot(this.settings)) as Settings);
        this.saveError = null;
        // Following a remote bridge, its limits and interval come by event after the reply.
        if (this.pending === 1) this.setSettings(this.held ?? saved);
      } catch (e) {
        this.saveError = errorMessage(e);
        // The next save sends this change again, with the later one.
        if (this.pending > 1) return;
        try {
          this.setSettings((await api.snapshot()).settings);
        } catch {
          // The backend is gone; the page shows the error.
        }
        this.switching = false;
      } finally {
        this.pending--;
      }
    });
    this.saving = run;
    return run;
  }

  /** The selected remote bridge, while following one. */
  get remote(): RemoteBridge | undefined {
    return selectedRemote(this.settings);
  }

  /** Time of the newest reading on any channel. */
  get newestTs(): number | null {
    return this.latest.reduce<number | null>((m, r) => (m === null || r.ts > m ? r.ts : m), null);
  }

  /** Active alerts of a metric, on any channel. */
  alertsFor(metric: string): ActiveAlert[] {
    return this.activeAlerts.filter((a) => a.metric === metric);
  }

  alertFor(metric: string): ActiveAlert | undefined {
    return this.activeAlerts.find((a) => a.metric === metric);
  }
}

/**
 * The latest readings with `r` in place. Readings come in order, also when the
 * clock was set back; only those of the start `snapshot` may be older than what
 * is here.
 */
export function mergeReading(latest: Reading[], r: Reading, snapshot = false): Reading[] {
  const same = (x: Reading) => x.channel === r.channel && x.sensor_id === r.sensor_id;
  const known = latest.find(same);
  if (snapshot && known && known.ts > r.ts) return latest;
  return [...latest.filter((x) => !same(x)), r].sort(
    (a, b) => a.channel - b.channel || (a.sensor_id ?? "").localeCompare(b.sensor_id ?? ""),
  );
}

/** The readings of channels that still have sensors. */
export function pruneLatest(latest: Reading[], sources: SensorSource[]): Reading[] {
  return latest.filter((r) => sources.some((s) => s.channel === r.channel && s.sensor_id === r.sensor_id));
}

export const live = new Live();
