<script lang="ts">
  import { onMount } from "svelte";
  import { ChartGroup, dataExtent, panBounds, panelLines } from "../lib/chart-group.svelte";
  import Banner from "../lib/components/Banner.svelte";
  import MetricCard from "../lib/components/MetricCard.svelte";
  import SegmentedControl from "../lib/components/SegmentedControl.svelte";
  import StatusPill from "../lib/components/StatusPill.svelte";
  import { fmtDateTime } from "../lib/format";
  import { fill, t } from "../lib/i18n/index.svelte";
  import { mergeReading, pruneLatest } from "../lib/live.svelte";
  import { chartStyle } from "../lib/palette";
  import { SPANS, type Span } from "../lib/time";
  import {
    METRICS,
    type ActiveAlert,
    type AlertRules,
    type ChartStyle,
    type DeviceState,
    type History,
    type Metric,
    type Reading,
    type TemperatureUnit,
  } from "../lib/types";
  import { HttpError, getJson, streamEvents } from "../lib/web-api";

  const linkToken = new URLSearchParams(location.hash.slice(1)).get("t");
  if (linkToken) {
    sessionStorage.setItem("t", linkToken);
    window.history.replaceState(null, "", location.pathname + location.search);
  }
  let token = sessionStorage.getItem("t");
  const listed = new URLSearchParams(location.search).get("metrics")?.split(",").filter(Boolean) ?? [];
  const wanted = listed.length ? listed : null;
  const badMetric = wanted?.find((x) => !METRICS.includes(x as Metric));

  let device = $state<DeviceState>({ status: "searching" });
  let latest = $state<Reading[]>([]);
  let activeAlerts = $state<ActiveAlert[]>([]);
  let unit = $state<TemperatureUnit>("celsius");
  let rules = $state<AlertRules | null>(null);
  let history = $state.raw<History | null>(null);
  let span = $state<Span>("24h");
  let problem = $state<"noToken" | "invalidLink" | "reconnecting" | "tooMany" | null>(null);
  let styles = $state<Partial<Record<Metric, ChartStyle>>>({});

  const group = new ChartGroup("web");
  let lastFetch = 0;
  let loads = 0;
  let stream: AbortController | null = null;
  let retry = 0;

  const shows = (m: Metric) => wanted === null || wanted.includes(m);
  const shown = $derived<DeviceState>(
    device.status === "ready" ? { ...device, sources: device.sources.filter((s) => shows(s.metric)) } : device,
  );
  const newest = $derived(
    latest
      .filter((r) => METRICS.some((m) => shows(m) && r[m] != null))
      .reduce<number | null>((m, r) => (m === null || r.ts > m ? r.ts : m), null),
  );
  // Without the bridge there are no current values, as in the app.
  const current = $derived(device.status === "ready" ? latest : []);
  const cards = $derived(
    METRICS.filter(shows)
      .map((m) => ({ m, lines: panelLines(device, m, history, history, current, group.zoom) }))
      .filter((c) => c.lines.length > 0),
  );

  function unauthorized(e: unknown): boolean {
    if (!token || !(e instanceof HttpError && e.status === 401)) return false;
    if (!linkToken) {
      sessionStorage.removeItem("t");
      token = null;
      return false;
    }
    problem = "invalidLink";
    stop();
    return true;
  }

  async function load() {
    const conf = SPANS.find((s) => s.key === span) ?? SPANS[2];
    const now = Date.now();
    lastFetch = now;
    const mine = ++loads;
    try {
      const [h, alerts] = await Promise.all([
        getJson<History>(`/api/v1/readings?from=${now - conf.ms}&to=${now + 1}&max_points=240`, token),
        getJson<{ rules: AlertRules }>("/api/v1/alerts", token), // the limits may have changed
      ]);
      if (mine !== loads) return;
      history = h;
      rules = alerts.rules;
      group.home = [h.from / 1000, h.to / 1000];
      group.bounds = panBounds(null, h);
      group.loaded = dataExtent(h);
    } catch (e) {
      if (mine === loads) lastFetch = 0; // tried again with the next reading
      if (!unauthorized(e)) console.error(e);
    }
  }

  function setSpan(v: Span) {
    span = v;
    group.reset();
    load();
  }

  function onEvent(event: string, data: unknown) {
    switch (event) {
      case "snapshot": {
        const s = data as {
          device: DeviceState;
          readings: Reading[];
          active_alerts: ActiveAlert[];
          temperature_unit: TemperatureUnit;
        };
        device = s.device;
        latest = s.readings;
        activeAlerts = s.active_alerts;
        unit = s.temperature_unit;
        problem = null;
        load();
        break;
      }
      case "reading": {
        latest = mergeReading(latest, data as Reading);
        const conf = SPANS.find((s) => s.key === span) ?? SPANS[2];
        if (!group.hovering && Date.now() - lastFetch >= conf.refreshMs) load();
        break;
      }
      case "device":
        device = data as DeviceState;
        if (device.status === "ready") latest = pruneLatest(latest, device.sources);
        break;
      case "alerts":
        activeAlerts = data as ActiveAlert[];
        break;
    }
  }

  async function connect() {
    if (problem === "invalidLink" || badMetric !== undefined) return;
    stop();
    const mine = (stream = new AbortController());
    let next: typeof problem = "reconnecting";
    try {
      rules = (await getJson<{ rules: AlertRules }>("/api/v1/alerts", token, mine.signal)).rules;
      await streamEvents(token, onEvent, mine.signal);
    } catch (e) {
      if (mine.signal.aborted || unauthorized(e)) return;
      if (e instanceof HttpError && e.status === 503) next = "tooMany";
      if (e instanceof HttpError && e.status === 401) next = "noToken";
    }
    if (mine.signal.aborted) return;
    problem = next;
    retry = window.setTimeout(connect, 3000);
  }

  function stop() {
    stream?.abort();
    stream = null;
    clearTimeout(retry);
  }

  onMount(() => {
    // A hidden page frees its event stream for other phones.
    const onVisibility = () => (document.hidden ? stop() : connect());
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("pagehide", stop);
    window.addEventListener("hashchange", () => location.reload());
    connect();
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("pagehide", stop);
      stop();
    };
  });
</script>

<main>
  <header>
    <h1>TOWER Bridge</h1>
    {#if problem !== "noToken" && problem !== "invalidLink" && badMetric === undefined}
      <StatusPill device={shown} />
    {/if}
    {#if newest !== null}
      <span class="updated"
        ><span class="muted">{t().overview.lastUpdate}</span>
        <span class="mono">{fmtDateTime(newest, { year: true, seconds: true })}</span></span
      >
    {/if}
  </header>
  {#if badMetric !== undefined}
    <Banner kind="error" title={fill(t().web.badMetrics, { value: badMetric })} />
  {:else if problem}
    <Banner kind={problem === "invalidLink" ? "error" : "info"} title={t().web[problem]} />
  {:else}
    <SegmentedControl
      label={t().chart.span}
      value={span}
      options={SPANS.map((s) => ({ value: s.key, label: t().chart.ranges[s.key] }))}
      onchange={setSpan}
    />
    {#if wanted !== null && device.status === "ready" && cards.length === 0}
      <Banner kind="info" title={t().web.emptyMetrics} />
    {/if}
    {#each cards as { m, lines } (m)}
      <MetricCard
        metric={m}
        {lines}
        {unit}
        {history}
        {group}
        rule={rules?.[m]}
        alerts={activeAlerts.filter((a) => a.metric === m)}
        style={chartStyle(styles, m)}
        onstyle={(st) => (styles = { ...styles, [m]: st })}
      />
    {/each}
  {/if}
</main>

<style>
  main {
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-width: 720px;
    margin: 0 auto;
    padding: max(12px, env(safe-area-inset-top)) max(12px, env(safe-area-inset-right))
      max(12px, env(safe-area-inset-bottom)) max(12px, env(safe-area-inset-left));
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
  }
  h1 {
    font-size: 18px;
    margin-right: auto;
  }
  .updated {
    flex-basis: 100%;
    font-size: 12px;
  }
</style>
