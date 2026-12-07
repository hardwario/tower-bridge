<script lang="ts">
  import { api, errorCode, errorMessage } from "../api";
  import { fill, t } from "../i18n/index.svelte";
  import { live } from "../live.svelte";
  import { lcdSource } from "../source";
  import type { LcdInfo, LedColor, LedState } from "../types";
  import DragHandle from "./DragHandle.svelte";
  import Icon from "./Icon.svelte";
  import SourceInfo from "./SourceInfo.svelte";
  import Toggle from "./Toggle.svelte";

  let { lcd, ondragstart }: { lcd: LcdInfo; ondragstart?: (e: PointerEvent) => void } = $props();

  const COLORS: LedColor[] = ["off", "red", "green", "blue", "yellow", "cyan", "magenta", "white"];

  let busy = $state(false);
  let error = $state<string | null>(null);

  const m = $derived(t().lcd);
  const source = $derived(lcdSource(live.device, lcd));

  async function set(led: LedState) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      live.lcd = await api.setLed(led);
    } catch (e) {
      const code = errorCode(e);
      error =
        code === "not_connected"
          ? t().overview.notConnectedError
          : code === "no_lcd"
            ? m.gone
            : fill(m.failed, { error: errorMessage(e) });
    } finally {
      busy = false;
    }
  }
</script>

<section class="card lcd">
  <div class="head">
    <h2><Icon name="bulb" size={16} /> {m.title}</h2>
    <span class="spacer"></span>
    {#if source}<SourceInfo sources={[source]} />{/if}
    {#if ondragstart}<DragHandle onstart={ondragstart} />{/if}
  </div>

  <div class="controls">
    <div class="colors" role="group" aria-label={m.title}>
      {#each COLORS as color (color)}
        <button
          type="button"
          class="btn color"
          class:current={lcd.led.color === color}
          aria-pressed={lcd.led.color === color}
          disabled={busy}
          onclick={() => set({ color, blink: lcd.led.blink })}
        >
          <span class="swatch {color}"></span>
          {m.colors[color]}
        </button>
      {/each}
    </div>
    <label class="blink">
      <Toggle
        checked={lcd.led.blink}
        disabled={busy}
        label={m.blink}
        onchange={(blink) => set({ color: lcd.led.color, blink })}
      />
      {m.blink}
    </label>
  </div>

  {#if error || lcd.alert_signal}
    <p class="detail" class:error={!!error}>
      {#if error}
        <Icon name="warning" size={14} /> {error}
      {:else}
        <Icon name="bell" size={14} /> {m.alertSignal}
      {/if}
    </p>
  {/if}
</section>

<style>
  .lcd {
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
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px 24px;
    margin-top: 14px;
  }
  /* An inline grid sizes its 1fr columns to the widest button, so all eight
     buttons are equally wide. */
  .colors {
    display: inline-grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
    max-width: 100%;
  }
  .color {
    justify-content: flex-start;
    min-width: 0;
  }
  .color.current {
    border-color: var(--text-2);
    background: var(--surface-2);
  }
  .swatch {
    flex: none;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--led);
  }
  .swatch.off {
    background: none;
    box-shadow: inset 0 0 0 1.5px var(--text-muted);
  }
  .swatch.red {
    --led: #e5484d;
  }
  .swatch.green {
    --led: #30a46c;
  }
  .swatch.blue {
    --led: #3e63dd;
  }
  .swatch.yellow {
    --led: #f5c400;
  }
  .swatch.cyan {
    --led: #00b8d4;
  }
  .swatch.magenta {
    --led: #d6409f;
  }
  .swatch.white {
    --led: #fff;
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }
  .blink {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--text-2);
  }
  .detail {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 18px;
    margin: 10px 0 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .detail.error {
    color: var(--warning-text);
  }
</style>
