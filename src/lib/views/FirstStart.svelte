<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { commands, type Vehicle_Serialize as Vehicle } from "#lib/bindings.js";
  import { app, loadStatus } from "#lib/app.svelte.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import { Input } from "#lib/components/ui/input/index.js";
  import { Label } from "#lib/components/ui/label/index.js";
  import { MICRO, Panel } from "#lib/components/readout/index.js";
  import * as Alert from "#lib/components/ui/alert/index.js";
  import ShipForm from "#lib/views/ShipForm.svelte";

  const TITLES = ["Screenshots folders", "UEX secret key", "Your Ship", "Game data"];

  let step = $state(1);
  let error = $state("");
  let busy = $state(false);
  let screenshotsLive = $state("");
  let screenshotsPtu = $state("");
  let globalIniLive: string | null = null;
  let globalIniPtu: string | null = null;
  let secretKey = $state("");
  let vehicles = $state<Vehicle[]>([]);

  // Static data starts loading in the background as soon as the app opens.
  const loaded = $derived((app.status?.staticLoadedAt ?? null) !== null);

  // Vehicles come with the game data, which may still be loading when the Ship step opens.
  $effect(() => {
    if (step === 3 && loaded)
      commands
        .listVehicles()
        .then((v) => (vehicles = v))
        .catch((e) => (error = String(e)));
  });

  onMount(async () => {
    const s = await commands.suggestFolders();
    screenshotsLive = s.screenshotsLive ?? "";
    screenshotsPtu = s.screenshotsPtu ?? "";
    globalIniLive = s.globalIniLive;
    globalIniPtu = s.globalIniPtu;
  });

  /** Picks a folder; the field only fills in, Next saves it. */
  async function browse(current: string): Promise<string> {
    try {
      const picked = await open({ directory: true, defaultPath: current || undefined });
      return typeof picked === "string" ? picked : current;
    } catch (e) {
      error = String(e);
      return current;
    }
  }

  async function saveFolders() {
    busy = true;
    error = "";
    try {
      const current = await commands.getSettings();
      await commands.saveSettings({
        ...current,
        screenshotsLive: screenshotsLive || null,
        screenshotsPtu: screenshotsPtu || null,
        globalIniLive: current.globalIniLive ?? globalIniLive,
        globalIniPtu: current.globalIniPtu ?? globalIniPtu,
      });
      step = 2;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function saveKey() {
    busy = true;
    error = "";
    try {
      await commands.setSecretKey(secretKey);
      secretKey = "";
      step = 3;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function finish() {
    await commands.completeFirstStart();
    await loadStatus();
  }
</script>

<div class="flex min-h-screen items-center justify-center p-6">
  <Panel title={TITLES[step - 1]} class="w-full max-w-xl">
    <p class="border-b px-4 py-2 {MICRO}">Step {step} of {TITLES.length}</p>
    <div class="space-y-4 p-4">
      {#if step === 1}
        <p class="text-sm text-muted-foreground">
          The Datarunner reads new screenshots from these folders. One per Environment; leave PTU
          empty if you don't play it.
        </p>
        <div class="space-y-1.5">
          <Label for="live" class={MICRO}>LIVE</Label>
          <div class="flex gap-2">
            <Input
              id="live"
              bind:value={screenshotsLive}
              placeholder="…\StarCitizen\LIVE\screenshots"
            />
            <Button
              variant="outline"
              onclick={async () => (screenshotsLive = await browse(screenshotsLive))}
            >
              Browse…
            </Button>
          </div>
        </div>
        <div class="space-y-1.5">
          <Label for="ptu" class={MICRO}>PTU</Label>
          <div class="flex gap-2">
            <Input
              id="ptu"
              bind:value={screenshotsPtu}
              placeholder="…\StarCitizen\PTU\screenshots"
            />
            <Button
              variant="outline"
              onclick={async () => (screenshotsPtu = await browse(screenshotsPtu))}
            >
              Browse…
            </Button>
          </div>
        </div>
      {:else if step === 2}
        <p class="text-sm text-muted-foreground">
          Paste the 40-character secret key from your
          <button
            type="button"
            class="underline underline-offset-2 hover:text-foreground"
            onclick={() => openUrl("https://uexcorp.space/account/home")}
          >
            UEX account page
          </button>. It is kept in your system's credential store. You can skip this: sharing Trades
          and sending Submissions wait until you add it in Settings.
        </p>
        <div class="space-y-1.5">
          <Label for="key" class={MICRO}>Secret key</Label>
          <Input id="key" type="password" autocomplete="off" bind:value={secretKey} />
        </div>
      {:else if step === 3}
        <p class="text-sm text-muted-foreground">
          Routes plan with your Ship's cargo capacity. Add your Ship now, or skip and add it in
          Settings.
        </p>
        <ShipForm {vehicles} onsaved={() => (step = 4)} oncancel={() => (step = 4)} />
      {:else}
        {#if loaded}
          <p class="text-sm">
            Loaded {app.status?.terminalCount} Terminals and {app.status?.commodityCount} commodities
            for Patch {app.status?.patch}. They stay available offline.
          </p>
        {:else if app.status?.lastError}
          <Alert.Root variant="destructive">
            <Alert.Title>Could not load game data</Alert.Title>
            <Alert.Description>
              {app.status.lastError} The app retries in a few minutes.
            </Alert.Description>
          </Alert.Root>
        {:else}
          <p class="text-sm text-muted-foreground" aria-live="polite">
            Loading Terminals, commodities and Ships from UEX…
          </p>
        {/if}
        <div class="space-y-1.5 border-t pt-4">
          <p class={MICRO}>How it works</p>
          <ol class="list-decimal space-y-1 pl-5 text-sm">
            <li>Take screenshots of a Terminal's shop in game.</li>
            <li>The Datarunner reads them into a Visit. Check it and Send it to UEX.</li>
            <li>
              Routes uses your Scans and UEX prices to plan Trades. The Quantum Ledger tracks your
              Profit.
            </li>
          </ol>
        </div>
      {/if}
      {#if error}
        <Alert.Root variant="destructive">
          <Alert.Description>{error}</Alert.Description>
        </Alert.Root>
      {/if}
    </div>
    <div class="flex justify-end gap-2 border-t px-4 py-3">
      {#if step === 1}
        <Button onclick={saveFolders} disabled={busy}>Next</Button>
      {:else if step === 2}
        <Button variant="ghost" onclick={() => (step = 3)} disabled={busy}>Skip</Button>
        <Button onclick={saveKey} disabled={busy || !secretKey.trim()}>Save and continue</Button>
      {:else if step === 3}
        <Button variant="ghost" onclick={() => (step = 4)}>Skip</Button>
      {:else}
        <Button onclick={finish} disabled={!loaded && !app.status?.lastError}>
          {loaded ? "Start" : "Continue without data"}
        </Button>
      {/if}
    </div>
  </Panel>
</div>
