<script lang="ts">
  import { t } from "../i18n/index.svelte";
  import Field from "./Field.svelte";
  import Icon from "./Icon.svelte";
  let { label, hint, value, onnew }: { label: string; hint: string; value: string; onnew: () => void } = $props();
  let showToken = $state(false);
  let tokenCopied = $state(false);

  async function copyToken(token: string) {
    try {
      await navigator.clipboard.writeText(token);
      tokenCopied = true;
      setTimeout(() => (tokenCopied = false), 2000);
    } catch (e) {
      console.error(e);
    }
  }
</script>

<Field {label} {hint}>
  <!-- Same length either way in a fixed-width monospace box, so toggling never reflows. -->
  <code class="token" aria-label={label}>{showToken ? value : "•".repeat(value.length)}</code>
  <button
    class="btn ghost icon"
    aria-pressed={showToken}
    aria-label={showToken ? t().common.hide : t().common.show}
    title={showToken ? t().common.hide : t().common.show}
    onclick={() => (showToken = !showToken)}
  >
    <Icon name={showToken ? "eye-off" : "eye"} size={15} />
  </button>
  <button class="btn ghost icon" aria-label={t().common.copy} title={t().common.copy} onclick={() => copyToken(value)}>
    <Icon name={tokenCopied ? "check" : "copy"} size={15} />
  </button>
  <button class="btn" onclick={onnew}>
    <Icon name="refresh" size={14} />
    {t().settings.api.newToken}
  </button>
</Field>

<style>
  .token {
    width: 240px;
    flex: none;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    padding: 4px 8px;
    border-radius: 6px;
    background: var(--surface-2);
    -webkit-user-select: text;
    user-select: text;
  }
  .btn.icon {
    width: 30px;
    padding: 0;
    justify-content: center;
    flex: none;
  }
</style>
