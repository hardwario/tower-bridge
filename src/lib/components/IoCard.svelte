<script lang="ts">
  import { api, errorCode, errorMessage } from "../api";
  import { fmtNumber } from "../format";
  import { fill, t } from "../i18n/index.svelte";
  import { live } from "../live.svelte";
  import { ioSource } from "../source";
  import type { Pull, SensorModuleInfo } from "../types";
  import DragHandle from "./DragHandle.svelte";
  import Icon from "./Icon.svelte";
  import SegmentedControl from "./SegmentedControl.svelte";
  import SourceInfo from "./SourceInfo.svelte";
  import Toggle from "./Toggle.svelte";

  let { io, ondragstart }: { io: SensorModuleInfo; ondragstart?: (e: PointerEvent) => void } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);

  const m = $derived(t().io);
  const source = $derived(ioSource(live.device, io));
  const pulls = $derived<{ value: Pull; label: string }[]>([
    { value: "off", label: t().common.off },
    { value: "4k7", label: `${fmtNumber(4.7, 1)} kΩ` },
    { value: "56r", label: "56 Ω" },
  ]);

  async function set(change: Partial<Pick<SensorModuleInfo, "vdd" | "a" | "b">>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      live.io = await api.setIo(change);
    } catch (e) {
      const code = errorCode(e);
      error =
        code === "not_connected"
          ? t().overview.notConnectedError
          : code === "no_sensor_module"
            ? m.gone
            : fill(m.failed, { error: errorMessage(e) });
    } finally {
      busy = false;
    }
  }
</script>

<section class="card io">
  <div class="head">
    <h2><Icon name="plug" size={16} /> {m.title}</h2>
    <span class="spacer"></span>
    {#if source}<SourceInfo sources={[source]} />{/if}
    {#if ondragstart}<DragHandle onstart={ondragstart} />{/if}
  </div>

  <div class="controls">
    <span class="row-label">VDD</span>
    <Toggle checked={io.vdd} disabled={busy} label="VDD" onchange={(vdd) => set({ vdd })} />
    <span class="row-label">A</span>
    <SegmentedControl options={pulls} value={io.a} label="A" disabled={busy} onchange={(a) => set({ a })} />
    <span class="row-label">B</span>
    <SegmentedControl options={pulls} value={io.b} label="B" disabled={busy} onchange={(b) => set({ b })} />
    <span class="row-label">{m.inputC}</span>
    <span class="input-c">
      <Toggle
        checked={live.settings?.io.read_input_c ?? false}
        label={m.inputC}
        onchange={(on) => live.save((s) => (s.io.read_input_c = on))}
      />
      {#if io.c !== null}<span class="level">{io.c ? m.high : m.low}</span>{/if}
    </span>
  </div>

  {#if io.c_status !== "ok"}
    <p class="detail">{io.c_status === "disabled" ? m.inputCOff : m.inputCUnsupported}</p>
  {/if}

  <p class="detail" class:error={!!error}>
    {#if error}
      <Icon name="warning" size={14} /> {error}
    {:else}
      {m.limits}
    {/if}
  </p>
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
  .controls {
    display: grid;
    grid-template-columns: max-content max-content;
    align-items: center;
    justify-items: start;
    gap: 8px 20px;
    margin-top: 14px;
  }
  .row-label {
    font-size: 13px;
    color: var(--text-2);
  }
  .input-c {
    display: inline-flex;
    align-items: center;
    gap: 10px;
  }
  .level {
    font-size: 13px;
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
