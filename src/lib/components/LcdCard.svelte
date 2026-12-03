<script lang="ts">
  import { api, errorCode, errorMessage } from "../api";
  import { fill, t } from "../i18n/index.svelte";
  import { live } from "../live.svelte";
  import { lcdSource } from "../source";
  import { LED_COLORS, type LcdInfo, type LedColor } from "../types";
  import DragHandle from "./DragHandle.svelte";
  import Icon from "./Icon.svelte";
  import SourceInfo from "./SourceInfo.svelte";
  import Toggle from "./Toggle.svelte";

  let { lcd, ondragstart }: { lcd: LcdInfo; ondragstart?: (e: PointerEvent) => void } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);

  const m = $derived(t().lcd);
  const source = $derived(lcdSource(live.device, lcd));
  /** What the LED shows now: an active alert makes it blink red over the user's colour. */
  const shown = $derived<LedColor>(lcd.alert_signal ? "red" : lcd.led.color);

  async function run(change: { color?: LedColor; blink?: boolean }) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      live.lcd = await api.setLed(change);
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
    <span class="state c-{shown}" role="status">
      <span class="state-label">{m.color}:</span>
      <span class="dot"></span>{m.colors[shown]}
    </span>
    <span class="spacer"></span>
    {#if source}<SourceInfo sources={[source]} />{/if}
    {#if ondragstart}<DragHandle onstart={ondragstart} />{/if}
  </div>

  <div class="controls">
    <div class="row" role="group" aria-labelledby="lcd-color">
      <span class="row-label" id="lcd-color">{m.color}</span>
      <div class="colors">
        {#each LED_COLORS as color (color)}
          <button
            type="button"
            class="btn c-{color}"
            class:current={lcd.led.color === color}
            aria-pressed={lcd.led.color === color}
            disabled={busy}
            onclick={() => run({ color })}
          >
            <span class="glyph"><span class="dot"></span></span>
            {m.colors[color]}
          </button>
        {/each}
      </div>
    </div>

    <div class="row">
      <span class="row-label">{m.blink}</span>
      <Toggle checked={lcd.led.blink} label={m.blink} disabled={busy} onchange={(blink) => run({ blink })} />
    </div>
  </div>

  <p class="detail" class:error={!!error}>
    {#if error}
      <Icon name="warning" size={14} /> {error}
    {:else if lcd.alert_signal}
      <Icon name="warning" size={14} /> {m.alertSignal}
    {:else}
      {m.displayNote}
    {/if}
  </p>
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
  .state {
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
  .state-label {
    color: var(--text-muted);
    font-weight: 400;
  }
  /* The dot in the colour of the LED; an unlit LED is an empty ring. */
  .dot {
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 50%;
    background: var(--led, transparent);
    box-shadow: inset 0 0 0 1.5px var(--led-edge, var(--text-muted));
  }
  .c-off {
    --led: transparent;
  }
  .c-red {
    --led: #d03b3b;
    --led-edge: #d03b3b;
  }
  .c-green {
    --led: #0ca30c;
    --led-edge: #0ca30c;
  }
  .c-blue {
    --led: #2a78d6;
    --led-edge: #2a78d6;
  }
  .c-yellow {
    --led: #e6b800;
    --led-edge: #e6b800;
  }
  .c-cyan {
    --led: #12b5cb;
    --led-edge: #12b5cb;
  }
  .c-magenta {
    --led: #c74bc7;
    --led-edge: #c74bc7;
  }
  /* White needs an edge on a light page. */
  .c-white {
    --led: #ffffff;
    --led-edge: var(--text-muted);
  }
  .controls {
    display: grid;
    gap: 10px;
    margin-top: 14px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .row-label {
    flex: none;
    min-width: 56px;
    font-size: 13px;
    color: var(--text-2);
  }
  .colors {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  /* The chosen colour shows by a border and a background, never a heavier
     weight (bolder text is wider, so the button would grow). */
  .btn {
    justify-content: flex-start;
  }
  .btn.current {
    border-color: var(--text-2);
    background: var(--surface-2);
  }
  .glyph {
    display: inline-flex;
    flex: none;
    justify-content: center;
    width: 16px;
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
