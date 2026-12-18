<script lang="ts">
  import { onMount } from "svelte";
  import { app, startStatus } from "#lib/app.svelte.js";
  import { writeSession } from "#lib/session.js";
  import { commands } from "#lib/bindings.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import * as Alert from "#lib/components/ui/alert/index.js";
  import * as Tabs from "#lib/components/ui/tabs/index.js";
  import FirstStart from "#lib/views/FirstStart.svelte";
  import Settings from "#lib/views/Settings.svelte";
  import Market from "#lib/views/Market.svelte";
  import Routes from "#lib/views/Routes.svelte";
  import Datarunner from "#lib/views/Datarunner.svelte";
  import QuantumLedger from "#lib/views/QuantumLedger.svelte";
  import StatusLine from "#lib/components/StatusLine.svelte";

  /** A newer version on the player's channel; checked once per start (ADR 0004). */
  const update = $state({ version: "", installing: false, error: "" });
  async function install() {
    update.installing = true;
    update.error = "";
    try {
      await commands.updateInstall(); // restarts the app when it succeeds
    } catch (e) {
      update.error = String(e);
      update.installing = false;
    }
  }

  $effect(() => writeSession("tab", app.tab, localStorage));

  onMount(() => {
    startStatus();
    // No internet or no release yet: just no notice.
    void commands.updateCheck().then(
      (found) => (update.version = found?.version ?? ""),
      () => {},
    );
  });
</script>

{#if !app.status}
  <p class="p-6 text-muted-foreground">{app.error || "Starting…"}</p>
{:else if !app.status.firstStartDone}
  <FirstStart />
{:else}
  <div class="flex h-screen flex-col">
    <Tabs.Root
      bind:value={
        () => (app.view === "settings" ? "" : app.tab), (v) => (app.tab = v as typeof app.tab)
      }
      class="flex min-h-0 flex-1 flex-col"
    >
      <header class="mb-3 flex items-center justify-between gap-4 border-b bg-card px-4 py-2">
        <div class="flex items-center gap-4">
          <span class="font-mono text-sm font-semibold tracking-[0.2em] text-primary uppercase">
            TDD Uplink
          </span>
          <!-- A click on any tab, the open one included, leaves Settings. -->
          <Tabs.List onclick={() => (app.view = "tabs")}>
            <Tabs.Trigger value="market">Market</Tabs.Trigger>
            <Tabs.Trigger value="routes">Routes</Tabs.Trigger>
            <Tabs.Trigger value="ledger">Quantum Ledger</Tabs.Trigger>
            <Tabs.Trigger value="datarunner">Datarunner</Tabs.Trigger>
          </Tabs.List>
        </div>
        <Button
          variant="ghost"
          size="sm"
          aria-label="Settings"
          aria-pressed={app.view === "settings"}
          class={app.view === "settings" ? "text-primary" : ""}
          onclick={() => (app.view = "settings")}
        >
          ⚙ Settings
        </Button>
      </header>
      <main class="min-h-0 flex-1 overflow-auto px-4 pb-4">
        {#if update.version}
          <Alert.Root class="mb-4">
            <Alert.Description class="flex flex-wrap items-center gap-2">
              <span>TDD Uplink {update.version} is available.</span>
              <Button size="sm" disabled={update.installing} onclick={install}>
                {update.installing ? "Installing…" : "Install and restart"}
              </Button>
              <Button size="sm" variant="ghost" onclick={() => (update.version = "")}>Later</Button>
              {#if update.error}<span class="text-destructive">{update.error}</span>{/if}
            </Alert.Description>
          </Alert.Root>
        {/if}
        {#if app.view === "settings"}
          <Settings />
        {:else}
          <Tabs.Content value="market"><Market /></Tabs.Content>
          <Tabs.Content value="routes"><Routes /></Tabs.Content>
          <!-- xl: the Datarunner fills <main> so its table can scroll on its own (#28). -->
          <Tabs.Content value="datarunner" class="xl:h-full"><Datarunner /></Tabs.Content>
          <Tabs.Content value="ledger"><QuantumLedger /></Tabs.Content>
        {/if}
      </main>
    </Tabs.Root>
    <StatusLine />
  </div>
{/if}
