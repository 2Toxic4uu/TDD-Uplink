<script lang="ts">
  import { onMount } from "svelte";
  import { commands } from "#lib/bindings.js";
  import { age } from "#lib/age.js";
  import { app, loadStatus } from "#lib/app.svelte.js";

  // Ages re-render once a minute; nothing else here runs on a timer.
  let now = $state(Date.now());
  onMount(() => {
    const t = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(t);
  });

  let refreshError = $state("");
  async function refresh() {
    refreshError = "";
    try {
      await commands.refreshNow();
    } catch (e) {
      refreshError = String(e);
    }
    await loadStatus();
  }

  const s = $derived(app.status);
  const shares = (n: number) => `${n} ${n === 1 ? "share" : "shares"}`;
  const item = "rounded px-1.5 py-0.5 hover:bg-muted hover:text-foreground";
</script>

{#if s}
  <footer
    class="flex flex-wrap items-center gap-x-1 border-t px-2 py-1 font-mono text-[11px] text-muted-foreground"
  >
    <button type="button" class={item} title="Refresh prices now" onclick={refresh}>
      {#if s.syncing}Updating prices…{:else}Prices
        <span class="tabular-nums">{age(s.pricesLoadedAt, now)}</span>{/if}
    </button>
    {#if s.patch}<span aria-hidden="true">·</span><span class="px-1.5">Patch {s.patch}</span>{/if}
    <span aria-hidden="true">·</span>
    <button
      type="button"
      class={item}
      title="Screenshots folders"
      onclick={() => (app.view = "settings")}
    >
      Scanner: {s.watching.length ? s.watching.join(", ") : "off"}
    </button>
    {#if s.sending > 0}
      <span aria-hidden="true">·</span>
      <button
        type="button"
        class="{item} text-primary"
        onclick={() => {
          app.view = "tabs";
          app.tab = "datarunner";
        }}
      >
        {#if app.sendProgress}
          Sending <span class="font-mono">
            {app.sendProgress.done} of {app.sendProgress.total}
          </span>{#if app.sendProgress.failed > 0}<span class="text-destructive">
              · {app.sendProgress.failed} failed
            </span>{/if}
        {:else}
          Sending <span class="font-mono">{s.sending}</span>
        {/if}
      </button>
    {/if}
    {#if s.sharesWaiting + s.sharesFailed > 0}
      <span aria-hidden="true">·</span>
      <button
        type="button"
        class="{item} text-primary"
        onclick={() => {
          app.view = "tabs";
          app.tab = "ledger";
        }}
      >
        {#if s.sharesWaiting > 0}{shares(s.sharesWaiting)} waiting{/if}
        {#if s.sharesWaiting > 0 && s.sharesFailed > 0}·{/if}
        {#if s.sharesFailed > 0}<span class="text-destructive">
            {shares(s.sharesFailed)} failed
          </span>{/if}
      </button>
    {/if}
    <span aria-hidden="true">·</span>
    {#if refreshError || s.lastError}
      <span class="truncate px-1.5 text-destructive" title={refreshError || s.lastError}>
        UEX: {refreshError || s.lastError}
      </span>
    {:else}
      <span class="px-1.5">UEX OK</span>
    {/if}
  </footer>
{/if}
