<script lang="ts">
  import { api, errorCode, errorMessage } from "../api";
  import { fill, t } from "../i18n/index.svelte";
  import { live } from "../live.svelte";
  import { modulesByChannel, nfcSource, sourcesOf } from "../source";
  import type { NfcInfo } from "../types";
  import DragHandle from "./DragHandle.svelte";
  import Icon from "./Icon.svelte";
  import SourceInfo from "./SourceInfo.svelte";

  let { nfc, ondragstart }: { nfc: NfcInfo; ondragstart?: (e: PointerEvent) => void } = $props();

  /** In UTF-8 bytes, as the tag stores it (nfc::MAX_URL). */
  const MAX_URL = 240;

  const m = $derived(t().nfc);
  const source = $derived(nfcSource(live.device, nfc));
  let draft = $state("");
  /** The draft follows the tag until the user edits it. */
  let edited = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  /** A moment of confirmation after a write (read back and verified). */
  let written = $state(false);
  let writtenTimer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    const url = nfc.url ?? "";
    if (!edited) draft = url;
  });

  /** A bare host name gets https://; anything with a scheme stays as it is. */
  function normalized(text: string): string {
    const s = text.trim();
    return s === "" || /^[a-z][a-z0-9+.-]*:/i.test(s) ? s : `https://${s}`;
  }

  const target = $derived(normalized(draft));

  async function write(e: SubmitEvent) {
    e.preventDefault();
    if (busy || !target) return;
    if (new TextEncoder().encode(target).length > MAX_URL) {
      error = fill(m.tooLong, { max: MAX_URL });
      return;
    }
    busy = true;
    error = null;
    try {
      // What the tag holds now, before its event comes round through the
      // service: the field would flick back to the old URL meanwhile.
      live.nfc = await api.writeNfcUrl(target);
      edited = false;
      written = true;
      clearTimeout(writtenTimer);
      writtenTimer = setTimeout(() => (written = false), 3000);
    } catch (err) {
      error =
        errorCode(err) === "not_connected"
          ? t().overview.notConnectedError
          : fill(m.failed, { error: errorMessage(err) });
    } finally {
      busy = false;
    }
  }

  const apiReady = $derived(!!live.settings?.api.enabled && !!live.settings?.api.allow_lan);
  let lan = $state<string | null>(null);
  void api.lanAddress().then((a) => (lan = a));
  let host = $state("");
  let channel = $state<number | null>(null);
  const channelModules = $derived(
    channel !== null && live.device.status === "ready"
      ? (modulesByChannel(sourcesOf(live.device)).find((e) => e.channel === channel)?.names ?? [])
      : null,
  );
  let linkBusy = $state(false);
  let linkError = $state<string | null>(null);
  let linkWritten = $state(false);
  let linkTimer: ReturnType<typeof setTimeout> | undefined;

  async function writeLink(e: SubmitEvent) {
    e.preventDefault();
    if (linkBusy) return;
    const h = host.trim();
    if (!/^[A-Za-z0-9.-]*$/.test(h)) {
      linkError = m.dashboardBadHost;
      return;
    }
    if (!h && !lan) {
      linkError = m.dashboardNoAddress;
      return;
    }
    linkBusy = true;
    linkError = null;
    try {
      live.nfc = await api.writeDashboardLink(host, channel);
      linkWritten = true;
      clearTimeout(linkTimer);
      linkTimer = setTimeout(() => (linkWritten = false), 3000);
    } catch (err) {
      linkError =
        errorCode(err) === "not_connected"
          ? t().overview.notConnectedError
          : fill(m.failed, { error: errorMessage(err) });
    } finally {
      linkBusy = false;
    }
  }
</script>

<section class="card nfc">
  <div class="head">
    <h2><Icon name="nfc" size={16} /> {m.title}</h2>
    <span class="spacer"></span>
    {#if source}<SourceInfo sources={[source]} />{/if}
    {#if ondragstart}<DragHandle onstart={ondragstart} />{/if}
  </div>

  <p class="current">
    <span class="muted">{m.current}</span>
    {#if nfc.url}
      <span class="url mono">{nfc.url}</span>
    {:else}
      <span class="muted">{m.none}</span>
    {/if}
  </p>

  <form class="write" onsubmit={write}>
    <input
      class="input"
      type="text"
      inputmode="url"
      spellcheck="false"
      autocomplete="off"
      placeholder="https://…"
      aria-label={m.url}
      bind:value={draft}
      oninput={() => {
        edited = true;
        error = null;
        written = false;
      }}
      disabled={busy}
    />
    <button class="btn" type="submit" disabled={busy || !target || target === (nfc.url ?? "")} aria-busy={busy}>
      <Icon name={busy ? "loader" : "nfc"} size={14} />
      {busy ? m.writing : m.write}
    </button>
  </form>
  <p class="detail" class:error={!!error} class:ok={written && !error} role="status">
    {#if error}<Icon name="warning" size={14} /> {error}{:else if written}<Icon name="check" size={14} />
      {m.written}{:else if !nfc.formatted}{m.emptyHint}{:else}{m.hint}{/if}
  </p>
  <label class="channel">
    <span class="muted">{m.dashboardChannel}</span>
    <select class="select" bind:value={channel} disabled={linkBusy}>
      <option value={null}>{m.dashboardAll}</option>
      {#each [0, 1] as n (n)}
        <option value={n}>{fill(t().overview.i2cChannel, { n })}</option>
      {/each}
    </select>
  </label>
  {#if channelModules}
    <p class="detail">
      {channelModules.length
        ? fill(m.dashboardChannelModules, { modules: channelModules.join(", ") })
        : m.dashboardChannelEmpty}
    </p>
  {/if}
  <form class="write" onsubmit={writeLink}>
    <input
      class="input"
      type="text"
      spellcheck="false"
      autocomplete="off"
      placeholder={lan ?? ""}
      aria-label={m.dashboardHost}
      bind:value={host}
      oninput={() => {
        linkError = null;
        linkWritten = false;
      }}
      disabled={linkBusy}
    />
    <button class="btn" type="submit" disabled={linkBusy || !apiReady} aria-busy={linkBusy}>
      <Icon name={linkBusy ? "loader" : "nfc"} size={14} />
      {linkBusy ? m.writing : m.writeDashboard}
    </button>
  </form>
  {#if lan}<p class="detail">{fill(m.dashboardHostHint, { address: lan })}</p>{/if}
  <p class="detail" class:error={!!linkError} class:ok={linkWritten && !linkError} role="status">
    {#if linkError}<Icon name="warning" size={14} /> {linkError}{:else if linkWritten}<Icon name="check" size={14} />
      {m.written}{:else}{apiReady ? m.dashboardHint : m.dashboardNeedsApi}{/if}
  </p>
</section>

<style>
  .nfc {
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
  .current {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 4px 10px;
    margin: 12px 0 0;
    font-size: 13px;
  }
  .url {
    overflow-wrap: anywhere;
    color: var(--text);
    -webkit-user-select: text;
    user-select: text;
  }
  .channel {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 10px;
    font-size: 13px;
  }
  .write {
    display: flex;
    gap: 8px;
    margin-top: 10px;
  }
  .write .input {
    flex: 1;
    min-width: 0;
    max-width: 520px;
  }
  .write .btn {
    flex-shrink: 0;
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
  .detail.ok {
    color: var(--good-text);
  }
</style>
