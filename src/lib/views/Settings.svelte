<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import {
    commands,
    type Settings_Serialize as Settings,
    type Ship_Serialize as Ship,
    type Vehicle_Serialize as Vehicle,
  } from "#lib/bindings.js";
  import { app, loadStatus } from "#lib/app.svelte.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import { Input } from "#lib/components/ui/input/index.js";
  import { Label } from "#lib/components/ui/label/index.js";
  import { MICRO, Panel, RISK_TAG } from "#lib/components/readout/index.js";
  import ShipForm from "#lib/views/ShipForm.svelte";

  type Field = keyof Settings;

  /** What the app has stored; each field saves on its own, on change. */
  let saved = $state<Settings | null>(null);
  /** What's in the fields, so a value that failed to save stays there to be fixed. */
  let draft = $state<Settings | null>(null);
  /** Per field: "saved" after a save, else the error. */
  let result = $state<Partial<Record<Field, string>>>({});

  onMount(async () => {
    saved = await commands.getSettings();
    draft = { ...saved };
  });

  /** Saves run one after another: each starts from what the one before stored, so two quick
   * edits can't write each other's old values back. */
  let queue: Promise<void> = Promise.resolve();

  function save<K extends Field>(field: K, value: Settings[K]): Promise<void> {
    if (draft) draft[field] = value;
    queue = queue.then(async () => {
      if (!saved || !draft) return;
      try {
        // Only this field changes: another field's unsaved mistake can't block it.
        saved = await commands.saveSettings({ ...saved, [field]: value });
        draft[field] = saved[field];
        result[field] = "saved";
        await loadStatus();
      } catch (e) {
        result[field] = String(e);
      }
    });
    return queue;
  }

  const text = (v: string) => (v.trim() ? v.trim() : null);

  async function browse(field: Field, directory: boolean) {
    const current = draft?.[field];
    try {
      const picked = await open({
        directory,
        defaultPath: typeof current === "string" ? current : undefined,
        filters: directory ? undefined : [{ name: "global.ini", extensions: ["ini"] }],
      });
      if (typeof picked === "string") await save(field, picked);
    } catch (e) {
      result[field] = String(e);
    }
  }

  const folders = [
    { field: "screenshotsLive", label: "Screenshots, LIVE", env: "LIVE", dir: true },
    { field: "screenshotsPtu", label: "Screenshots, PTU", env: "PTU", dir: true },
    { field: "globalIniLive", label: "global.ini, LIVE", env: "LIVE", dir: false },
    { field: "globalIniPtu", label: "global.ini, PTU", env: "PTU", dir: false },
  ] as const;

  /** The state badge of a folder or file field. */
  function folderState(f: (typeof folders)[number]): { text: string; ok: boolean } {
    if (!saved?.[f.field]) return { text: "Not set", ok: false };
    if (!f.dir) return { text: "In use", ok: true };
    return app.status?.watching.includes(f.env)
      ? { text: "Watching", ok: true }
      : { text: "Not watched", ok: false };
  }

  // Keys: the input only shows while replacing one, or when none is set.
  let replacing = $state<"key" | "token" | null>(null);
  let typed = $state({ key: "", token: "" });
  let keyError = $state("");

  async function keyAction(action: () => Promise<unknown>) {
    keyError = "";
    try {
      await action();
      replacing = null;
      typed = { key: "", token: "" };
      await loadStatus();
    } catch (e) {
      keyError = String(e);
    }
  }

  // Ships: the form shows for one Ship at a time ("new" adds one).
  let ships = $state<Ship[]>([]);
  let vehicles = $state<Vehicle[]>([]);
  let editing = $state<number | "new" | null>(null);
  let shipError = $state("");
  /** Ship whose Remove asks "Yes / No". */
  let removing = $state<number | null>(null);
  /** How many Trades the Ship being removed has. */
  let removingTrades = $state(0);
  async function askRemove(id: number) {
    removingTrades = await commands.shipTradeCount(id).catch(() => 0);
    removing = id;
  }

  async function loadShips() {
    shipError = "";
    try {
      [ships, vehicles] = await Promise.all([commands.listShips(), commands.listVehicles()]);
    } catch (e) {
      shipError = String(e);
    }
  }
  onMount(loadShips);

  async function removeShip(s: Ship) {
    try {
      await commands.removeShip(s.id);
      await loadShips();
    } catch (e) {
      shipError = String(e);
    }
    removing = null;
  }

  const hasKey = $derived(!!app.status?.hasSecretKey);
  const hasToken = $derived(!!app.status?.hasOwnAppToken);
</script>

{#snippet tag(text: string, good: boolean)}
  <span
    class="{RISK_TAG} border {good
      ? 'border-primary/50 text-primary'
      : 'border-border text-muted-foreground'}"
  >
    {text}
  </span>
{/snippet}

{#snippet saveState(field: Field)}
  {#if result[field] === "saved"}
    <span class="font-mono text-[11px] text-muted-foreground">Saved</span>
  {:else if result[field]}
    <span class="text-sm text-destructive">{result[field]}</span>
  {/if}
{/snippet}

{#snippet keyInput(id: "key" | "token", label: string, saveIt: (v: string) => Promise<unknown>)}
  <div class="flex gap-2">
    <Input
      {id}
      type="password"
      autocomplete="off"
      aria-label={label}
      placeholder="Paste it here"
      bind:value={typed[id]}
    />
    <Button disabled={!typed[id].trim()} onclick={() => keyAction(() => saveIt(typed[id]))}>
      Save
    </Button>
    {#if replacing === id}
      <Button variant="ghost" onclick={() => ((replacing = null), (typed[id] = ""))}>Cancel</Button>
    {/if}
  </div>
{/snippet}

<div class="mx-auto grid max-w-6xl gap-4 py-2 xl:grid-cols-2">
  <Panel title="UEX account">
    <div class="space-y-4 p-4">
      <p class="text-sm text-muted-foreground">
        Keys stay in your system's credential store and are never shown again.
      </p>
      <div class="space-y-2">
        <div class="flex items-center gap-2">
          <Label for="key" class={MICRO}>Secret key</Label>
          {#if hasKey}{@render tag("Set", true)}
          {:else}{@render tag("Not set: needed to send Scans", false)}{/if}
          {#if hasKey && replacing !== "key"}
            <Button size="sm" variant="ghost" class="ml-auto" onclick={() => (replacing = "key")}>
              Replace
            </Button>
            <Button
              size="sm"
              variant="ghost"
              class="text-destructive"
              onclick={() => keyAction(() => commands.clearSecretKey())}
            >
              Remove
            </Button>
          {/if}
        </div>
        {#if !hasKey || replacing === "key"}
          {@render keyInput("key", "Secret key", (v) => commands.setSecretKey(v))}
        {/if}
      </div>

      <details class="rounded-md border px-3 py-2" open={hasToken || replacing === "token"}>
        <summary class="cursor-pointer text-sm text-muted-foreground select-none">
          Advanced: own app token
        </summary>
        <div class="mt-3 space-y-2">
          <div class="flex items-center gap-2">
            <Label for="token" class={MICRO}>App token</Label>
            {@render tag(
              hasToken
                ? "Your own"
                : app.status?.hasBuiltinAppToken
                  ? "Built-in"
                  : "None: set your own",
              hasToken || !!app.status?.hasBuiltinAppToken,
            )}
            {#if replacing !== "token"}
              <Button
                size="sm"
                variant="ghost"
                class="ml-auto"
                onclick={() => (replacing = "token")}
              >
                {hasToken ? "Replace" : "Set your own"}
              </Button>
              {#if hasToken}
                <Button
                  size="sm"
                  variant="ghost"
                  class="text-destructive"
                  onclick={() => keyAction(() => commands.clearOwnAppToken())}
                >
                  Use built-in
                </Button>
              {/if}
            {/if}
          </div>
          {#if replacing === "token"}
            {@render keyInput("token", "App token", (v) => commands.setOwnAppToken(v))}
          {/if}
          <p class="text-sm text-muted-foreground">
            Only needed if the built-in token stops working or you build the app yourself. Create
            one under
            <button
              type="button"
              class="underline underline-offset-2 hover:text-foreground"
              onclick={() => openUrl("https://uexcorp.space/api/apps/")}
            >
              UEX › My Apps
            </button>.
          </p>
        </div>
      </details>
      {#if keyError}<p class="text-sm text-destructive">{keyError}</p>{/if}
    </div>
  </Panel>

  {#if draft}
    <Panel title="Game folders">
      <div class="space-y-4 p-4">
        <p class="text-sm text-muted-foreground">
          New screenshots in these folders become Scans. global.ini is only needed for non-English
          game clients.
        </p>
        {#each folders as f (f.field)}
          {@const st = folderState(f)}
          <div class="space-y-1.5">
            <div class="flex items-center gap-2">
              <Label for={f.field} class={MICRO}>{f.label}</Label>
              {@render tag(st.text, st.ok)}
              {@render saveState(f.field)}
            </div>
            <div class="flex gap-2">
              <Input
                id={f.field}
                value={draft[f.field] ?? ""}
                aria-invalid={!!result[f.field] && result[f.field] !== "saved"}
                onchange={(e) => save(f.field, text(e.currentTarget.value))}
              />
              <Button variant="outline" onclick={() => browse(f.field, f.dir)}>Browse…</Button>
            </div>
          </div>
        {/each}
      </div>
    </Panel>

    <Panel title="Ships">
      <div class="space-y-2 p-4">
        <p class="text-sm text-muted-foreground">
          Routes plan for the Ship you pick there. Capacity comes from the model unless you set your
          own.
        </p>
        {#each ships as s (s.id)}
          {#if editing === s.id}
            <ShipForm
              ship={s}
              {vehicles}
              onsaved={() => ((editing = null), loadShips())}
              oncancel={() => (editing = null)}
            />
          {:else}
            <div
              class="-mx-4 flex items-center gap-2 border-b border-white/[0.06] px-4 py-2 hover:bg-white/[0.03]"
            >
              <span class="font-medium">{s.name}</span>
              {#if s.modelName && s.modelName !== s.name}
                <span class="text-sm text-muted-foreground">{s.modelName}</span>
              {/if}
              {#if s.capacityScu}
                <span class="font-mono text-sm">{s.capacityScu.toLocaleString()} SCU</span>
              {:else}
                {@render tag("Capacity needed", false)}
              {/if}
              <Button size="sm" variant="ghost" class="ml-auto" onclick={() => (editing = s.id)}>
                Edit
              </Button>
              {#if removing === s.id}
                <span class="text-sm">
                  Remove {s.name}?
                  {#if removingTrades}
                    Its {removingTrades} Trade{removingTrades === 1 ? "" : "s"} keep their history but
                    lose their Ship.
                  {/if}
                </span>
                <Button size="sm" variant="destructive" onclick={() => removeShip(s)}>Yes</Button>
                <Button size="sm" variant="ghost" onclick={() => (removing = null)}>No</Button>
              {:else}
                <Button
                  size="sm"
                  variant="ghost"
                  class="text-destructive"
                  onclick={() => askRemove(s.id)}
                >
                  Remove
                </Button>
              {/if}
            </div>
          {/if}
        {:else}
          <p class="text-sm text-muted-foreground">No Ships yet.</p>
        {/each}
        {#if editing === "new"}
          <ShipForm
            {vehicles}
            onsaved={() => ((editing = null), loadShips())}
            oncancel={() => (editing = null)}
          />
        {:else}
          <Button variant="outline" class="w-fit" onclick={() => (editing = "new")}>
            Add Ship
          </Button>
        {/if}
        {#if shipError}<p class="text-sm text-destructive">{shipError}</p>{/if}
      </div>
    </Panel>

    <Panel title="Prices">
      <div class="space-y-1.5 p-4">
        <p class="text-sm text-muted-foreground">
          How often prices reload from UEX. Never below 30 minutes, to respect UEX's limits.
        </p>
        <div class="flex items-center gap-2">
          <Label for="refresh" class={MICRO}>Refresh every (minutes, 30–240)</Label>
          {@render saveState("refreshMinutes")}
        </div>
        <Input
          id="refresh"
          type="number"
          min="30"
          max="240"
          class="w-32"
          value={draft.refreshMinutes}
          aria-invalid={!!result.refreshMinutes && result.refreshMinutes !== "saved"}
          onchange={(e) => save("refreshMinutes", Number(e.currentTarget.value))}
        />
      </div>
    </Panel>

    <Panel title="Quantum Ledger">
      <div class="space-y-1.5 p-4">
        <p class="text-sm text-muted-foreground">
          A new Session starts after a break this long between Trades.
        </p>
        <div class="flex items-center gap-2">
          <Label for="session-gap" class={MICRO}>New Session after a break of (hours)</Label>
          {@render saveState("sessionGapHours")}
        </div>
        <Input
          id="session-gap"
          type="number"
          min="0.5"
          max="24"
          step="0.5"
          class="w-32"
          value={draft.sessionGapHours}
          aria-invalid={!!result.sessionGapHours && result.sessionGapHours !== "saved"}
          onchange={(e) => save("sessionGapHours", Number(e.currentTarget.value))}
        />
        <div class="flex items-center gap-2 pt-2">
          <label class="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={draft?.shareTradesAutomatically ?? false}
              onchange={(e) => save("shareTradesAutomatically", e.currentTarget.checked)}
            />
            Share new Trades with UEX automatically
          </label>
          {@render saveState("shareTradesAutomatically")}
        </div>
        <p class="text-sm text-muted-foreground">
          Off: every Trade stays in the app unless you share it. PTU Trades and Write-offs are never
          shared.
        </p>
      </div>
    </Panel>

    <Panel title="App">
      <div class="space-y-4 p-4">
        <p class="text-sm text-muted-foreground">
          TDD Uplink checks for a new version on each start and installs it only when you click.
        </p>
        <div class="space-y-1.5">
          <div class="flex items-center gap-2">
            <Label for="channel" class={MICRO}>Update channel</Label>
            {@render saveState("updateChannel")}
          </div>
          <!-- Same look as the Input component; there's no house select yet. -->
          <select
            id="channel"
            class="block h-8 rounded-md border border-input bg-background px-2 text-sm"
            value={draft.updateChannel ?? ""}
            onchange={(e) => save("updateChannel", e.currentTarget.value || null)}
          >
            <option value="">Same as this version</option>
            <option value="stable">Stable</option>
            <option value="beta">Beta</option>
          </select>
        </div>
        <Button
          variant="outline"
          class="w-fit"
          onclick={() => commands.openDataFolder().catch((e: unknown) => (keyError = String(e)))}
        >
          Open data folder
        </Button>
        <div class="space-y-1.5">
          <div class="flex items-center gap-2">
            <label class="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={draft?.collectOcrMisses ?? false}
                onchange={(e) => save("collectOcrMisses", e.currentTarget.checked)}
              />
              Collect OCR misses
            </label>
            {@render saveState("collectOcrMisses")}
          </div>
          <p class="text-sm text-muted-foreground">
            When you send a Visit, the rows the OCR got wrong and what you corrected them to go into
            a folder per day, with a crop of the shop panel. Nothing about your PC is in them, so
            you can share the folder to help improve the reading. Nothing is sent anywhere.
          </p>
          <Button
            variant="outline"
            class="w-fit"
            onclick={() =>
              commands.openOcrMissesFolder().catch((e: unknown) => (keyError = String(e)))}
          >
            Open OCR misses folder
          </Button>
        </div>
      </div>
    </Panel>
  {/if}
</div>
