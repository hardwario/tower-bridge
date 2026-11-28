<script lang="ts">
  import { api, errorCode, errorMessage } from "../api";
  import { NO_VALUE, fmtNumber } from "../format";
  import { fill, t } from "../i18n/index.svelte";
  import { live } from "../live.svelte";
  import { ioSource } from "../source";
  import type { InputStatus, IoChange, Pull, SensorModuleInfo } from "../types";
  import DragHandle from "./DragHandle.svelte";
  import Icon from "./Icon.svelte";
  import SegmentedControl from "./SegmentedControl.svelte";
  import SourceInfo from "./SourceInfo.svelte";
  import Toggle from "./Toggle.svelte";

  let { io, ondragstart }: { io: SensorModuleInfo; ondragstart?: (e: PointerEvent) => void } = $props();

  const PULLS: Pull[] = ["off", "4k7", "56r"];

  const uid = $props.id();
  const m = $derived(t().io);
  const source = $derived(ioSource(live.device, io));
  /** "4.7 kΩ" follows the decimal separator the user chose; "56 Ω" is the same in every language. */
  const pulls = $derived(
    PULLS.map((value) => ({
      value,
      label: { off: t().common.off, "4k7": `${fmtNumber(4.7, 1)} kΩ`, "56r": "56 Ω" }[value],
    })),
  );

  /**
   * What was just asked and the module has not confirmed yet. It is shown
   * meanwhile, so the controls answer at once (and the keyboard focus, which
   * the segmented control moves right after a key, lands on the new choice).
   */
  let asked = $state<IoChange>({});
  /** Counts the commands: only the answer to the newest one may replace the state. */
  let calls = 0;
  let error = $state<string | null>(null);

  const hasVdd = $derived(io.vdd !== null);
  const vdd = $derived(asked.vdd ?? io.vdd ?? false);
  const a = $derived(asked.a ?? io.a);
  const b = $derived(asked.b ?? io.b);

  const readInputC = $derived(live.settings?.io.read_input_c ?? false);
  const level = $derived(io.c_status === "ok" ? io.c : null);
  const notes = $derived<Record<InputStatus, string | null>>({
    disabled: m.inputCDisabled,
    not_available: m.inputCNotAvailable,
    unsupported: m.inputCUnsupported,
    ok: null,
  });
  /** Why terminal C shows no level; none while it does. */
  const cNote = $derived(notes[io.c_status]);

  async function change(c: IoChange) {
    asked = { ...asked, ...c };
    const mine = ++calls;
    error = null;
    try {
      const next = await api.setIo(c);
      if (mine === calls) live.io = next;
    } catch (e) {
      const code = errorCode(e);
      error =
        code === "not_connected"
          ? t().overview.notConnectedError
          : code === "no_sensor_module"
            ? m.gone
            : code === "no_vdd_switch"
              ? m.vddNotAvailable
              : fill(m.failed, { error: errorMessage(e) });
    } finally {
      // From the last answer on, the module's own state shows again (also after a failure).
      if (mine === calls) asked = {};
    }
  }
</script>

<section class="card io">
  <div class="head">
    <h2><Icon name="io" size={16} /> {m.title}</h2>
    <span class="spacer"></span>
    {#if source}<SourceInfo sources={[source]} />{/if}
    {#if ondragstart}<DragHandle onstart={ondragstart} />{/if}
  </div>

  <div class="body">
    <!-- The rows are cells of one grid, so the labels and the controls line up. -->
    <div class="controls">
      <div class="row">
        <span class="row-label">VDD</span>
        <div class="cell">
          <Toggle checked={vdd} disabled={!hasVdd} label="VDD" onchange={(v) => change({ vdd: v })} />
        </div>
        {#if !hasVdd}<p class="note">{m.vddNotAvailable}</p>{/if}
      </div>

      <div class="row">
        <span class="row-label">A</span>
        <div class="cell">
          <SegmentedControl label="A" value={a} options={pulls} onchange={(v) => change({ a: v })} />
        </div>
      </div>

      <div class="row">
        <span class="row-label">B</span>
        <div class="cell">
          <SegmentedControl label="B" value={b} options={pulls} onchange={(v) => change({ b: v })} />
        </div>
      </div>

      <div class="row" role="group" aria-labelledby="{uid}-c">
        <span class="row-label" id="{uid}-c">C</span>
        <div class="cell">
          <label class="read">
            <Toggle
              checked={readInputC}
              disabled={io.c_status === "not_available" || !live.settings}
              label={m.readInputC}
              onchange={(v) => live.save((x) => (x.io.read_input_c = v))}
            />
            {m.readInputC}
          </label>
          {#if io.c_status === "ok"}
            <!-- High and low are levels, not good and bad: no status colours. -->
            <span class="level" role="status">
              <span class="dot" class:high={level === true}></span>{level === null ? NO_VALUE : level ? m.high : m.low}
            </span>
          {/if}
        </div>
        {#if cNote}<p class="note">{cNote}</p>{/if}
      </div>
    </div>

    <p class="limits">
      <Icon name="info" size={14} />
      <span>{m.limits}</span>
    </p>
  </div>

  {#if error}
    <p class="detail error" role="alert"><Icon name="warning" size={14} /> {error}</p>
  {/if}
</section>

<style>
  .io {
    padding: 16px 18px 14px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  h2 {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
  }
  .spacer {
    flex: 1;
  }
  /* The note beside the controls, or under them in a narrow window. */
  .body {
    display: flex;
    align-items: flex-start;
    flex-wrap: wrap;
    gap: 14px 40px;
    margin-top: 14px;
  }
  /* The second column has the width of the longest note (46ch), whatever notes are shown: the controls
     keep their size, and the limits note beside them its place, when terminal C changes state. */
  .controls {
    display: grid;
    grid-template-columns: max-content minmax(0, 46ch);
    align-items: center;
    gap: 10px 14px;
    max-width: 100%;
  }
  .row {
    display: contents;
  }
  .row-label {
    font-size: 13px;
    color: var(--text-2);
  }
  .cell {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 16px;
    min-width: 0;
  }
  .read {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }
  /* The level of terminal C: a filled dot is high, a ring is low. */
  .level {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 2px 10px 2px 8px;
    border-radius: 999px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    font-size: 12.5px;
    font-weight: 500;
    color: var(--text-2);
  }
  .dot {
    flex-shrink: 0;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.5px var(--text-muted);
  }
  .dot.high {
    background: var(--text-2);
    box-shadow: none;
  }
  /* Under the control it explains, in the grid's second column; the width
     keeps a long text from stretching the grid. */
  .note {
    grid-column: 2;
    max-width: 46ch;
    margin: -4px 0 0;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--text-muted);
  }
  .limits {
    display: flex;
    align-items: flex-start;
    flex: 1 1 260px;
    gap: 8px;
    max-width: 62ch;
    margin: 0;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--text-muted);
  }
  .limits :global(svg) {
    flex-shrink: 0;
    margin-top: 2px;
  }
  .detail {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 10px 0 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .detail.error {
    color: var(--warning-text);
  }
</style>
