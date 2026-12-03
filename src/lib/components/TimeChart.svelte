<script lang="ts">
  /**
   * Interactive time-series chart: an average line with min/max band per
   * I²C channel, lines at the window's minimum, average and maximum, threshold
   * lines, synced crosshair with a value tooltip and the exact time on the
   * x-axis. The visible window is shared
   * through a ChartGroup: drag to pan, Ctrl/Cmd+scroll or pinch to zoom around
   * the pointer, Shift+drag to zoom into a range. Plain
   * scrolling scrolls the page. The window never leaves the data.
   */
  import uPlot from "uplot";
  import { onDestroy, untrack } from "svelte";
  import { seriesOf, zoomHint, type ChartGroup } from "../chart-group.svelte";
  import { fmtAxis, fmtClock, fmtDateTime, fmtNumber } from "../format";
  import { i18n, t } from "../i18n/index.svelte";
  import { bandColor } from "../palette";
  import type { LineKey } from "../series";
  import { chartTheme, theme, type ChartTheme } from "../theme.svelte";
  import type { AlertRule, History, Metric, TemperatureUnit } from "../types";
  import { decimals, toDisplay, unitLabel } from "../units";

  let {
    metric,
    history,
    unit,
    group,
    rule,
    lines,
    markers = [],
    show = { min: false, avg: true, max: false },
    height = 170,
    compact = false,
  }: {
    metric: Metric;
    history: History;
    unit: TemperatureUnit;
    group: ChartGroup;
    rule?: AlertRule;
    /** One line per I²C channel and further sensor on one, with its colour for the current theme and its name; hidden ones stay out of sight. */
    lines: { key: LineKey; color: string; name?: string; hidden?: boolean }[];
    /** Times (Unix ms) of marks made in the data, drawn as thin vertical lines. */
    markers?: number[];
    /** Horizontal lines at the window's minimum, average and maximum. */
    show?: { min: boolean; avg: boolean; max: boolean };
    height?: number;
    compact?: boolean;
  } = $props();

  const MIN_SPAN: Record<Metric, number> = { temperature: 2, humidity: 5, illuminance: 20, pressure: 2, co2: 50, voc: 50 };
  const HOUR = 3_600_000;

  let el: HTMLDivElement;
  let tip: HTMLDivElement;
  /** The pointer is over this chart: only it shows the value tooltip, the
      others just the synced crosshair. */
  let hovered = false;
  let pill: HTMLDivElement;
  let plot: uPlot | null = null;
  let width = $state(0);
  let fontsReady = $state(false);
  document.fonts?.ready.then(() => (fontsReady = true));

  function convert(arr: (number | null)[]): (number | null)[] {
    return arr.map((v) => (v === null ? null : toDisplay(metric, v, unit)));
  }

  /** Each line takes three series after x: min, max, avg. */
  function chartData(): uPlot.AlignedData {
    const none = history.t.map(() => null);
    const data: (number | null)[][] = [];
    for (const line of lines) {
      const s = seriesOf(history, metric, line.key);
      data.push(s ? convert(s.min) : none, s ? convert(s.max) : none, s ? convert(s.avg) : none);
    }
    return [history.t, ...data] as uPlot.AlignedData;
  }

  const avgIndex = (k: number) => 3 + k * 3;

  function xRange(): [number, number] {
    return group.zoom ?? group.home ?? [history.from / 1000, history.to / 1000];
  }

  /** The alert limits in display units, while the rule is on. */
  function thresholds(): { min: number | null; max: number | null } | null {
    if (!rule?.enabled) return null;
    const show = (v: number | null) => (v === null ? null : toDisplay(metric, v, unit));
    return { min: show(rule.min), max: show(rule.max) };
  }

  /**
   * The alert limits as a light red band over the values beyond them, under
   * the data lines, with a thin line where the limit is (the user chose bands
   * over dashed lines, which looked like the min and max lines).
   */
  function drawLimits(u: uPlot, th: ChartTheme, limits: ReturnType<typeof thresholds>) {
    if (!limits) return;
    const ctx = u.ctx;
    const pr = uPlot.pxRatio;
    const { left, top, width: w, height: h } = u.bbox;
    const bottom = top + h;
    const at = (v: number) => u.valToPos(v, "y", true);
    const edge = (y: number) => {
      if (y <= top || y >= bottom) return;
      ctx.globalAlpha = 0.55;
      ctx.strokeStyle = th.critical;
      ctx.lineWidth = pr;
      ctx.beginPath();
      ctx.moveTo(left, Math.round(y) + 0.5);
      ctx.lineTo(left + w, Math.round(y) + 0.5);
      ctx.stroke();
      ctx.globalAlpha = 1;
    };
    ctx.save();
    ctx.fillStyle = th.criticalWeak;
    if (limits.max !== null) {
      const y = Math.min(bottom, Math.max(top, at(limits.max)));
      if (y > top) ctx.fillRect(left, top, w, y - top);
      edge(at(limits.max));
    }
    if (limits.min !== null) {
      const y = Math.min(bottom, Math.max(top, at(limits.min)));
      if (y < bottom) ctx.fillRect(left, y, w, bottom - y);
      edge(at(limits.min));
    }
    ctx.restore();
  }

  /** The marks made in the data (a button of the LCD Module), as thin vertical lines under the data lines. */
  function drawMarkers(u: uPlot, th: ChartTheme) {
    const ctx = u.ctx;
    const pr = uPlot.pxRatio;
    const { left, top, width: w, height: h } = u.bbox;
    ctx.save();
    ctx.strokeStyle = th.muted;
    ctx.globalAlpha = 0.7;
    ctx.lineWidth = pr;
    for (const ts of markers) {
      const x = Math.round(u.valToPos(ts / 1000, "x", true)) + 0.5;
      if (x < left || x > left + w) continue;
      ctx.beginPath();
      ctx.moveTo(x, top);
      ctx.lineTo(x, top + h);
      ctx.stroke();
    }
    ctx.restore();
  }

  const spanMs = (u: uPlot) => ((u.scales.x.max ?? 0) - (u.scales.x.min ?? 0)) * 1000;

  /** Time under the crosshair, as precise as the data: seconds only for sub-minute buckets. */
  function cursorTime(ts: number, span: number): string {
    const sameDay = new Date(ts).toDateString() === new Date().toDateString();
    return span > 12 * HOUR || !sameDay
      ? fmtDateTime(ts, { seconds: history.bucket_ms < 60_000 })
      : fmtClock(ts, history.bucket_ms < 60_000);
  }

  /** Data indices inside the current x scale. */
  function visibleRange(u: uPlot): [number, number] {
    const xs = u.data[0];
    const min = u.scales.x.min ?? -Infinity;
    const max = u.scales.x.max ?? Infinity;
    let i0 = 0;
    while (i0 < xs.length && xs[i0] < min) i0++;
    let i1 = xs.length - 1;
    while (i1 >= 0 && xs[i1] > max) i1--;
    return [i0, i1];
  }

  function drawOverlays(u: uPlot, th: ChartTheme) {
    const ctx = u.ctx;
    const pr = uPlot.pxRatio;
    const { left, width: w } = u.bbox;
    ctx.save();

    // Minimum, average and maximum of the visible window, per line.
    const [i0, i1] = visibleRange(u);
    const level = (v: number, stroke: string, dash: number[], width: number) => {
      const y = Math.round(u.valToPos(v, "y", true)) + 0.5;
      ctx.strokeStyle = stroke;
      ctx.lineWidth = width * pr;
      ctx.setLineDash(dash.map((x) => x * pr));
      ctx.beginPath();
      ctx.moveTo(left, y);
      ctx.lineTo(left + w, y);
      ctx.stroke();
    };
    lines.forEach((line, k) => {
      if (line.hidden) return;
      const mins = u.data[avgIndex(k) - 2] as (number | null)[];
      const maxs = u.data[avgIndex(k) - 1] as (number | null)[];
      const avgs = u.data[avgIndex(k)] as (number | null)[];
      let sum = 0;
      let n = 0;
      let min = Infinity;
      let max = -Infinity;
      for (let i = i0; i <= i1; i++) {
        const a = avgs[i];
        if (a === null) continue;
        sum += a;
        n++;
        min = Math.min(min, mins[i] ?? a);
        max = Math.max(max, maxs[i] ?? a);
      }
      if (n === 0) return;
      // Extremes dashed in the line's colour; the average dotted, neutral
      // for a single line and in the line's colour when there are several.
      if (show.min) level(min, line.color, [6, 3], 1.25);
      if (show.max) level(max, line.color, [6, 3], 1.25);
      if (show.avg) level(sum / n, lines.length > 1 ? line.color : th.muted, [2, 3], 1);
    });
    ctx.setLineDash([]);
    ctx.restore();
  }

  function updateCursor(u: uPlot, d: number, label: string) {
    const idx = u.cursor.idx;
    const left = u.cursor.left ?? -1;
    const at = (series: number) => (idx === null || idx === undefined ? null : (u.data[series][idx] as number | null));
    const values = lines
      .map((line, k) => ({ line, avg: at(avgIndex(k)), lo: at(avgIndex(k) - 2), hi: at(avgIndex(k) - 1) }))
      .filter((v) => !v.line.hidden);
    if (!hovered || idx === null || idx === undefined || left < 0 || values.every((v) => v.avg === null)) {
      tip.style.display = "none";
      pill.style.display = "none";
      return;
    }
    const ts = u.data[0][idx] * 1000;

    tip.replaceChildren();
    for (const { line, avg, lo, hi } of values) {
      if (avg === null) continue;
      const row = document.createElement("div");
      row.className = "row";
      const v = document.createElement("div");
      v.className = "v";
      if (lines.length > 1) {
        // Which line: its colour.
        const dot = document.createElement("span");
        dot.className = "dot";
        dot.style.background = line.color;
        v.append(dot);
      }
      v.append(`${fmtNumber(avg, d)} ${label}`);
      if (lines.length > 1 && line.name) {
        // Colour alone does not tell the lines apart for everyone.
        const n = document.createElement("span");
        n.className = "n";
        n.textContent = line.name;
        v.append(n);
      }
      row.append(v);
      // The bucket's range, labelled, and always there so the box keeps its height.
      if (lo !== null && hi !== null) {
        const r = document.createElement("div");
        r.className = "r";
        r.textContent = `${t().common.min} ${fmtNumber(lo, d)} · ${t().common.max} ${fmtNumber(hi, d)}`;
        row.append(r);
      }
      tip.append(row);
    }
    tip.style.display = "block";
    const x = u.over.offsetLeft + left;
    const tw = tip.offsetWidth;
    tip.style.left = `${x + 12 + tw > width ? x - 12 - tw : x + 12}px`;

    // Exact time on the x-axis under the crosshair.
    pill.textContent = cursorTime(ts, spanMs(u));
    pill.style.display = "block";
    const pw = pill.offsetWidth;
    pill.style.left = `${Math.max(0, Math.min(x - pw / 2, width - pw))}px`;
    pill.style.top = `${u.over.offsetTop + u.over.offsetHeight + 2}px`;
  }

  /** Drag pans (Shift+drag selects a range, see setSelect); used as uPlot's mousedown. */
  function onMouseDown(u: uPlot, e: MouseEvent, select: (e: MouseEvent) => null) {
    if (e.button !== 0) return;
    if (e.shiftKey) {
      select(e);
      return;
    }
    const [a, b] = xRange();
    const width = u.over.clientWidth;
    const x0 = e.clientX;
    let moved = false;
    const move = (ev: MouseEvent) => {
      const dx = ev.clientX - x0;
      if (!moved && Math.abs(dx) < 3) return;
      moved = true;
      u.over.classList.add("panning");
      group.setWindow(a - (dx / width) * (b - a), b - a);
    };
    const up = () => {
      document.removeEventListener("mousemove", move);
      document.removeEventListener("mouseup", up);
      u.over.classList.remove("panning");
    };
    document.addEventListener("mousemove", move);
    document.addEventListener("mouseup", up);
  }

  /** Ctrl/Cmd+scroll and pinch zoom around the pointer, sideways scrolling pans; plain scrolling is the page's. */
  function attachGestures(u: uPlot) {
    const over = u.over;
    over.addEventListener("mouseenter", () => (hovered = true));
    over.addEventListener("mouseleave", () => (hovered = false));
    const valAt = (clientX: number) => u.posToVal(clientX - over.getBoundingClientRect().left, "x");
    let gesture: number | null = null;

    over.addEventListener(
      "wheel",
      (e) => {
        const px = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? over.clientHeight : 1;
        const dx = e.deltaX * px;
        const dy = e.deltaY * px;
        if (e.ctrlKey || e.metaKey) {
          // Ctrl/Cmd+wheel, and trackpad pinch (which arrives as Ctrl+wheel).
          e.preventDefault();
          if (gesture === null) group.zoomAt(valAt(e.clientX), Math.exp(Math.max(-50, Math.min(50, dy)) * 0.01));
        } else if (Math.abs(dx) > Math.abs(dy)) {
          e.preventDefault();
          const [a, b] = xRange();
          group.setWindow(a + (dx / over.clientWidth) * (b - a), b - a);
        }
      },
      { passive: false },
    );

    // WebKit reports trackpad pinch as gesture events rather than Ctrl+wheel.
    type Gesture = UIEvent & { scale: number; clientX: number };
    over.addEventListener("gesturestart", (e) => {
      e.preventDefault();
      gesture = 1;
    });
    over.addEventListener("gesturechange", (e) => {
      e.preventDefault();
      const g = e as Gesture;
      if (gesture === null || !g.scale) return;
      group.zoomAt(valAt(g.clientX), gesture / g.scale);
      gesture = g.scale;
    });
    over.addEventListener("gestureend", () => (gesture = null));
  }

  function build() {
    plot?.destroy();
    plot = null;
    if (!el || width <= 0) return;
    const th = chartTheme();
    const d = decimals(metric);
    const label = unitLabel(metric, unit);
    const limits = thresholds();
    // Without visible data the y range is a placeholder; a band clamped to
    // its edge would fill the plot and look like an alert.
    let noData = false;
    const fontFamily = getComputedStyle(document.documentElement).getPropertyValue("--font").trim();
    const axisFont = `${compact ? 10 : 11}px ${fontFamily}`;

    const opts: uPlot.Options = {
      width,
      height,
      padding: compact ? [14, 4, 0, 4] : [14, 10, 0, 2],
      legend: { show: false },
      cursor: {
        y: false,
        sync: { key: group.key },
        drag: { x: true, y: false, setScale: false },
        bind: {
          mousedown: (u, _target, select) => (e) => {
            onMouseDown(u, e, select);
            return null;
          },
        },
        points: {
          size: (_u, i) => (i > 0 && i % 3 === 0 ? 8 : 0),
          width: 2,
          stroke: () => th.surface,
          fill: (_u, i) => lines[Math.floor((i - 1) / 3)]?.color ?? th.muted,
        },
      },
      scales: {
        x: { time: true, auto: false, range: (_u, min, max) => [min, max] },
        y: {
          range: (_u, lo, hi) => {
            noData = lo === null || hi === null || !Number.isFinite(lo) || !Number.isFinite(hi);
            if (lo === null || hi === null || noData) return [0, 1];
            const span = Math.max(hi - lo, MIN_SPAN[metric]);
            const mid = (lo + hi) / 2;
            return [mid - span * 0.68, mid + span * 0.68];
          },
        },
      },
      axes: [
        {
          stroke: th.muted,
          font: axisFont,
          grid: { stroke: th.grid, width: 1 },
          ticks: { show: false },
          size: compact ? 22 : 30,
          space: compact ? 64 : 76,
          values: (u, splits, _axis, _space, incr) =>
            splits.map((v) => {
              // Drop labels that would be cut off at the plot's edges.
              const label = fmtAxis(v * 1000, spanMs(u), incr * 1000);
              const x = u.valToPos(v, "x");
              const half = label.length * 3.3;
              const w = u.bbox.width / uPlot.pxRatio;
              return x + half > w + 4 || (compact && x - half < -4) ? "" : label;
            }),
        },
        {
          show: !compact,
          stroke: th.muted,
          font: axisFont,
          grid: { stroke: th.grid, width: 1 },
          ticks: { show: false },
          size: 52,
          // As many decimals as the tick spacing needs (0.25 apart: 23.75),
          // at least the metric's.
          values: (_u, vals, _axis, _space, incr) => {
            const need = stepDecimals(incr);
            return vals.map((v) => fmtNumber(v, Math.max(need, d === 0 && Math.abs(v) >= 1000 ? 0 : d)));
          },
        },
      ],
      series: [
        {},
        // A hidden line's series are left out of the drawing and the y range.
        ...lines.flatMap((line) => [
          { stroke: "transparent", show: !line.hidden, points: { show: false } },
          { stroke: "transparent", show: !line.hidden, points: { show: false } },
          { stroke: line.color, width: 2, show: !line.hidden, points: { show: false } },
        ]),
      ],
      bands: lines.map((line, k) => ({
        series: [avgIndex(k) - 1, avgIndex(k) - 2] as [number, number],
        fill: bandColor(line.color, theme.effective === "dark"),
      })),
      hooks: {
        drawAxes: [
          (u) => {
            if (!noData) drawLimits(u, th, limits);
            drawMarkers(u, th);
          },
        ],
        draw: [(u) => drawOverlays(u, th)],
        setCursor: [(u) => updateCursor(u, d, label)],
        setSelect: [
          (u) => {
            if (u.select.width > 6) {
              group.setZoom(u.posToVal(u.select.left, "x"), u.posToVal(u.select.left + u.select.width, "x"));
            }
            u.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
          },
        ],
      },
    };
    plot = new uPlot(opts, chartData(), el);
    const [xMin, xMax] = xRange();
    plot.setScale("x", { min: xMin, max: xMax });
    attachGestures(plot);
  }

  // Rebuild when the look changes (unit, thresholds, size, theme, language, formats, fonts).
  $effect(() => {
    void [
      unit,
      ruleKey,
      linesKey,
      show.min,
      show.avg,
      show.max,
      width,
      height,
      compact,
      theme.effective,
      i18n.lang,
      i18n.dateFormat,
      i18n.timeFormat,
      i18n.decimal,
      fontsReady,
    ];
    untrack(build);
  });

  /** The limits drawn; a settings save gives a new rule object, which is no change. */
  const ruleKey = $derived(rule ? `${rule.enabled}:${rule.min}:${rule.max}` : "");

  /** Decimals needed to tell ticks `incr` apart: 0.25 needs 2, 2.5 needs 1. */
  function stepDecimals(incr: number): number {
    for (let d = 0; d < 6; d++) {
      const scaled = incr * 10 ** d;
      if (Math.abs(scaled - Math.round(scaled)) < 1e-6 * Math.max(1, scaled)) return d;
    }
    return 6;
  }

  /** What the lines are; a new array with the same lines is no change. */
  const linesKey = $derived(lines.map((l) => `${l.key}:${l.color}:${l.name ?? ""}:${l.hidden ? 1 : 0}`).join());

  // New data or zoom: update in place, keeping the crosshair where it is.
  // Only new data, a zoom or other lines count, not a parent re-rendering.
  $effect(() => {
    void history;
    void linesKey;
    void markers;
    const data = untrack(chartData);
    const [xMin, xMax] = xRange();
    if (!plot) return;
    plot.setData(data);
    plot.setScale("x", { min: xMin, max: xMax });
  });

  onDestroy(() => plot?.destroy());
</script>

<div
  class="chart"
  class:compact
  data-markers={markers.length}
  bind:clientWidth={width}
  style:height="{height}px"
  style:--series={(lines.find((l) => !l.hidden) ?? lines[0])?.color}
  role="img"
  aria-label="{t().metrics[metric]} ({unitLabel(metric, unit)})"
  title={zoomHint()}
  onpointerenter={() => (group.hovering = true)}
  onpointerleave={() => (group.hovering = false)}
>
  <div bind:this={el}></div>
  <div class="tip" bind:this={tip}></div>
  <div class="pill" bind:this={pill}></div>
</div>

<style>
  .chart {
    position: relative;
    width: 100%;
  }
  .tip {
    display: none;
    position: absolute;
    top: 4px;
    z-index: 2;
    padding: 5px 9px;
    border-radius: 8px;
    background: var(--surface);
    border: 1px solid var(--border-strong);
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.12);
    pointer-events: none;
    white-space: nowrap;
  }
  .tip :global(.row + .row) {
    margin-top: 3px;
  }
  .tip :global(.v) {
    display: flex;
    align-items: center;
    gap: 6px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .tip :global(.n) {
    margin-left: 4px;
    font-weight: 400;
    color: var(--text-muted);
  }
  .tip :global(.dot) {
    flex-shrink: 0;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .tip :global(.r) {
    font-size: 12px;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  .pill {
    display: none;
    position: absolute;
    z-index: 2;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--text);
    color: var(--surface);
    font-size: 11px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    pointer-events: none;
  }
  .chart :global(.u-over) {
    cursor: crosshair;
  }
  .chart :global(.u-over.panning) {
    cursor: grabbing;
  }
  .chart :global(.u-select) {
    background: color-mix(in srgb, var(--series) 16%, transparent);
  }
</style>
