<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { Tooltip } from "bits-ui";
  import {
    commands,
    type Commodity_Serialize as Commodity,
    type Ledger_Serialize as Ledger,
    type Run_Serialize as Run,
    type Ship_Serialize as Ship,
    type Terminal_Serialize as Terminal,
    type Trade_Serialize as Trade,
    type TradeDefaults_Serialize as TradeDefaults,
    type Vehicle_Serialize as Vehicle,
  } from "#lib/bindings.js";
  import { app } from "#lib/app.svelte.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import { Input } from "#lib/components/ui/input/index.js";
  import { Label } from "#lib/components/ui/label/index.js";
  import { MICRO, Panel, Segmented } from "#lib/components/readout/index.js";
  import { isOnUex, missingBuy, pickRun, runKey } from "#lib/ledger.js";
  import { priceOf, totalOf } from "#lib/trade.js";
  import RunTrades from "#lib/views/RunTrades.svelte";
  import SessionList from "#lib/views/SessionList.svelte";
  import ShipForm from "#lib/views/ShipForm.svelte";
  import SearchSelect from "#lib/components/SearchSelect.svelte";

  const KINDS = [
    { value: "buy", label: "Buy" },
    { value: "sell", label: "Sell" },
    { value: "write_off", label: "Write-off" },
  ] as const;
  const ENVS = [
    { value: "LIVE", label: "LIVE" },
    { value: "PTU", label: "PTU" },
  ];

  let ships = $state<Ship[]>([]);
  let vehicles = $state<Vehicle[]>([]);
  let terminals = $state<Terminal[]>([]);
  let commodities = $state<Commodity[]>([]);
  let trades = $state<Trade[]>([]);
  let ledger = $state<Ledger>({ sessions: [], unassigned: [], history: [] });
  /** Which environment's Runs the Ledger shows. */
  let ledgerEnv = $state("LIVE");
  /** The selected Run's first Trade id, "unassigned" or "history". */
  let selectedKey = $state<number | "unassigned" | "history" | null>(null);
  /** Trades split or merged this session; the Trade has no mark field, so this is what Undo knows. */
  /** Time for a new Trade (the missing Buy goes just before the Run's first Trade). */
  let newAt = $state<number | null>(null);
  let error = $state("");
  let addingShip = $state(false);

  // The Log Trade form. Terminal and commodity are typed names picked from a list.
  let shipId = $state<number | null>(null);
  let kind = $state<"buy" | "sell" | "write_off">("buy");
  let terminalText = $state("");
  let commodityText = $state("");
  let scu = $state<number | null>(null);
  let price = $state<number | null>(null);
  let total = $state<number | null>(null);
  let fee = $state<number | null>(null);
  let environment = $state("LIVE");
  /** The Share with UEX box; starts as the "share automatically" setting. */
  let share = $state(false);
  let autoShare = false;
  /** The Trade loaded for editing; null logs a new one. */
  let editing = $state<Trade | null>(null);
  let confirmDelete = $state(false);
  let saving = $state(false);

  const terminalByName = $derived(new Map(terminals.map((t) => [t.fullName, t])));
  const commodityByName = $derived(new Map(commodities.map((c) => [c.name, c])));
  // The shared picker searches the hint too: a commodity by its code (#47), a Terminal by location.
  const terminalItems = $derived(
    terminals.map((t) => ({ id: t.id, label: t.fullName, hint: t.location })),
  );
  const commodityItems = $derived(
    commodities.map((c) => ({ id: c.id, label: c.name, hint: c.code })),
  );
  const terminalById = $derived(new Map(terminals.map((t) => [t.id, t])));
  const commodityById = $derived(new Map(commodities.map((c) => [c.id, c])));
  const shipById = $derived(new Map(ships.map((s) => [s.id, s])));

  const tName = (id: number | null) => (id == null ? "" : (terminalById.get(id)?.fullName ?? ""));
  const cName = (id: number | null) => (id == null ? "" : (commodityById.get(id)?.name ?? ""));
  const tradeById = $derived(new Map(trades.map((t) => [t.id, t])));
  const shownSessions = $derived(
    ledger.sessions
      .map((s) => ({ ...s, runs: s.runs.filter((r) => r.environment === ledgerEnv) }))
      .filter((s) => s.runs.length > 0),
  );
  const allRuns = $derived(shownSessions.flatMap((s) => s.runs));
  const showHistory = $derived(selectedKey === "history" && ledger.history.length > 0);
  const selectedRun = $derived(
    selectedKey === "unassigned" || showHistory
      ? null
      : pickRun(allRuns, selectedKey === "history" ? null : selectedKey),
  );
  const shownTrades = $derived(
    (showHistory
      ? ledger.history
      : selectedRun
        ? selectedRun.tradeIds
        : selectedKey === "unassigned" || allRuns.length === 0
          ? ledger.unassigned
          : []
    ).flatMap((id) => tradeById.get(id) ?? []),
  );
  // Runs are newest first, so an earlier Run of the same Ship comes after this one.
  const canMerge = $derived(
    selectedRun != null &&
      allRuns.slice(allRuns.indexOf(selectedRun) + 1).some((r) => r.shipId === selectedRun.shipId),
  );
  const openRuns = $derived(allRuns.filter((r) => r.open));
  const runCommodities = (r: Run) =>
    [
      ...new Set(
        r.tradeIds.flatMap((id) => tradeById.get(id) ?? []).map((t) => cName(t.commodityId)),
      ),
    ].join(", ");

  const money = (v: number | null | undefined) =>
    v == null ? "" : `¤${v.toLocaleString(undefined, { maximumFractionDigits: 2 })}`;
  const when = (at: number) =>
    new Date(at * 1000).toLocaleString(undefined, {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });

  function fill(d: TradeDefaults) {
    if (d.kind !== "write_off") kind = d.kind;
    terminalText = tName(d.terminalId ?? null);
    commodityText = cName(d.commodityId ?? null);
    scu = d.scu ?? null;
    price = d.price ?? null;
    total = scu && price != null ? totalOf(scu, price) : null;
    environment = d.environment;
  }

  async function loadDefaults(forShip: number | null) {
    try {
      const d = await commands.tradeDefaults(forShip);
      shipId = d.shipId ?? shipId ?? ships[0]?.id ?? null;
      fill(d);
    } catch (e) {
      error = String(e);
    }
  }

  async function loadShips() {
    [ships, vehicles] = await Promise.all([commands.listShips(), commands.listVehicles()]);
  }
  // Trades and the Ledger built from them always reload together.
  async function loadTrades() {
    [trades, ledger] = await Promise.all([commands.listTrades(), commands.getLedger()]);
  }

  onMount(() => {
    // Rust emits this after each share outcome and an import that changed Trades.
    const unlisten = listen(
      "trades-changed",
      () => void loadTrades().catch((e) => (error = String(e))),
    );
    void (async () => {
      try {
        autoShare = (await commands.getSettings()).shareTradesAutomatically;
        share = autoShare;
        [terminals, commodities] = await Promise.all([
          commands.listTerminals(),
          commands.listCommodities(),
          loadShips(),
          loadTrades(),
        ]);
        // A pick that opened this tab wins over the defaults.
        if (!app.ledgerPick) await loadDefaults(null);
        // No Terminals or commodities yet (no first sync): the pick can't apply, drop it.
        if (!terminals.length || !commodities.length) app.ledgerPick = null;
      } catch (e) {
        error = String(e);
        app.ledgerPick = null;
      }
    })();
    return () => void unlisten.then((f) => f());
  });

  // A sync or Settings change may have added or removed Ships and Trades.
  $effect(() => {
    void app.status?.pricesLoadedAt;
    if (app.tab !== "ledger") return;
    void Promise.all([loadShips(), loadTrades()]).catch((e) => (error = String(e)));
  });

  async function mark(id: number, m: "split" | "merge" | null) {
    try {
      await commands.setRunMark(id, m);
      await loadTrades();
    } catch (e) {
      error = String(e);
    }
  }

  function addMissingBuy() {
    if (!selectedRun) return;
    const m = missingBuy(selectedRun, trades);
    if (!m) return;
    editing = null;
    confirmDelete = false;
    share = autoShare;
    shipId = m.shipId;
    kind = "buy";
    fee = null;
    terminalText = "";
    commodityText = cName(m.commodityId);
    scu = m.scu;
    price = null;
    total = null;
    environment = m.environment;
    newAt = m.tradedAt;
  }

  // Opened from a Route: Log Buy, pre-filled.
  $effect(() => {
    const p = app.ledgerPick;
    if (!p || terminals.length === 0 || commodities.length === 0) return;
    editing = null;
    confirmDelete = false;
    shipId = p.shipId;
    kind = "buy";
    terminalText = tName(p.terminalId);
    commodityText = cName(p.commodityId);
    scu = p.scu;
    price = p.price;
    total = totalOf(p.scu, p.price);
    fee = null;
    share = autoShare;
    environment = "LIVE";
    newAt = null;
    app.ledgerPick = null;
  });

  function onShip(id: number) {
    shipId = id;
    if (!editing) void loadDefaults(id);
  }

  const onScu = (v: number | null) => {
    scu = v;
    total = v && price != null ? totalOf(v, price) : total;
  };
  const onPrice = (v: number | null) => {
    price = v;
    total = scu && v != null ? totalOf(scu, v) : null;
  };
  const onTotal = (v: number | null) => {
    total = v;
    price = scu && v != null ? priceOf(scu, v) : price;
  };
  const num = (e: Event & { currentTarget: HTMLInputElement }) =>
    e.currentTarget.value === "" ? null : Number(e.currentTarget.value);

  function load(t: Trade) {
    editing = t;
    newAt = null;
    confirmDelete = false;
    // An Unassigned Trade stays without a Ship until the player picks one: saving assigns it.
    shipId = t.shipId;
    kind = t.kind;
    terminalText = tName(t.terminalId ?? null);
    commodityText = cName(t.commodityId);
    scu = t.scu;
    price = t.price ?? null;
    total = t.price != null ? totalOf(t.scu, t.price) : null;
    fee = t.fee ?? null;
    environment = t.environment;
    // Ticked while an add is still waiting or failed; unticking keeps the Trade local.
    share = t.uexId == null && t.share != null;
  }

  async function reset() {
    editing = null;
    newAt = null;
    confirmDelete = false;
    share = autoShare;
    fee = null;
    await loadDefaults(shipId);
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    const terminal = terminalByName.get(terminalText.trim());
    const commodity = commodityByName.get(commodityText.trim());
    if (shipId == null) return (error = "Pick or add a Ship.");
    const writeOff = kind === "write_off";
    if (!writeOff && !terminal) return (error = "Pick a Terminal from the list.");
    if (!commodity) return (error = "Pick a commodity from the list.");
    if (!scu || scu <= 0) return (error = "SCU must be more than 0.");
    if (!writeOff && (price == null || price < 0)) return (error = "Enter the price or the total.");
    // The fee is a u32 in Rust.
    if (!writeOff && fee != null && (!Number.isInteger(fee) || fee < 0 || fee > 4_294_967_295))
      return (error = "The fee must be a whole number of aUEC, 0 or more.");
    saving = true;
    error = "";
    const trade = {
      shipId,
      terminalId: writeOff ? null : terminal!.id,
      commodityId: commodity.id,
      kind,
      scu,
      price: writeOff ? null : price,
      fee: writeOff ? null : fee,
      tradedAt: editing?.tradedAt ?? newAt ?? Math.floor(Date.now() / 1000),
      environment,
      share:
        writeOff || environment === "PTU" || (editing != null && isOnUex(editing)) ? false : share,
    };
    try {
      if (editing) await commands.editTrade(editing.id, trade);
      else await commands.addTrade(trade);
      await loadTrades();
      await reset();
    } catch (err) {
      error = String(err);
    } finally {
      saving = false;
    }
  }

  async function remove() {
    if (!editing) return;
    try {
      await commands.deleteTrade(editing.id);
      await loadTrades();
      await reset();
    } catch (err) {
      error = String(err);
    }
  }
</script>

<div class="grid gap-4 xl:grid-cols-[18rem_minmax(0,1fr)_26rem]">
  <SessionList
    sessions={shownSessions}
    unassigned={ledger.unassigned.length}
    history={ledger.history.length}
    selected={selectedRun ? runKey(selectedRun) : showHistory ? "history" : selectedKey}
    bind:environment={ledgerEnv}
    shipName={(id) => shipById.get(id)?.name ?? ""}
    commodities={runCommodities}
    {money}
    {when}
    onselect={(k) => (selectedKey = k)}
  />
  <div class="min-w-0 space-y-2">
    {#if error}<p class="text-sm text-destructive">{error}</p>{/if}
    <!-- A fresh list per selection, so ticked Trades don't come back with another Run. -->
    {#key selectedKey}
      <RunTrades
        run={selectedRun}
        trades={shownTrades}
        editingId={editing?.id ?? null}
        {canMerge}
        terminalName={tName}
        commodityName={cName}
        {money}
        {when}
        onload={load}
        onmark={mark}
        onaddbuy={addMissingBuy}
        history={showHistory}
        {ships}
        onchanged={async () => {
          await loadTrades();
          // "Delete here too" may have removed the Trade the form is editing.
          if (editing && !trades.some((t) => t.id === editing?.id)) await reset();
        }}
        onerror={(m) => (error = m)}
      />
    {/key}
  </div>

  <aside class="xl:sticky xl:top-0 xl:self-start">
    <Panel title={editing ? "Edit Trade" : "Log Trade"} class="bg-card text-sm">
      {#if addingShip || !ships.length}
        <div class="space-y-2 p-4">
          <p class="text-sm text-muted-foreground">Add the Ship the Trade belongs to.</p>
          <ShipForm
            {vehicles}
            onsaved={async (id) => {
              addingShip = false;
              await loadShips();
              onShip(id);
            }}
            oncancel={() => (addingShip = false)}
          />
        </div>
      {:else}
        <form class="space-y-3 p-4" onsubmit={save}>
          <div class="flex items-center justify-between gap-3">
            <Segmented options={KINDS} bind:value={kind} label="Trade type" />
            {#if kind !== "write_off" && environment !== "PTU" && !(editing && isOnUex(editing))}
              <!-- Not the title attribute: that never shows on keyboard focus. -->
              <Tooltip.Provider delayDuration={200}>
                <Tooltip.Root>
                  <label class="flex items-center gap-2 text-xs">
                    <Tooltip.Trigger>
                      {#snippet child({ props })}
                        <input {...props} type="checkbox" bind:checked={share} />
                      {/snippet}
                    </Tooltip.Trigger>
                    Share with UEX
                  </label>
                  <Tooltip.Portal>
                    <Tooltip.Content
                      sideOffset={4}
                      class="z-50 max-w-64 rounded-md border bg-popover px-2 py-1 font-sans text-xs text-popover-foreground shadow-md"
                    >
                      Adds the Trade to your UEX trade log. It isn't a price report.
                    </Tooltip.Content>
                  </Tooltip.Portal>
                </Tooltip.Root>
              </Tooltip.Provider>
            {/if}
          </div>
          <div class="space-y-1.5">
            <Label for="trade-ship" class={MICRO}>Ship</Label>
            <div class="flex gap-2">
              <select
                id="trade-ship"
                class="block h-8 min-w-0 flex-1 rounded-md border border-input bg-background px-2 text-sm"
                value={shipId}
                onchange={(e) => onShip(Number(e.currentTarget.value))}
              >
                {#each ships as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
              </select>
              <Button type="button" size="sm" variant="outline" onclick={() => (addingShip = true)}>
                Add Ship
              </Button>
            </div>
          </div>
          {#if kind !== "write_off"}
            <div class="space-y-1.5">
              <Label class={MICRO}>Terminal</Label>
              <SearchSelect
                items={terminalItems}
                value={terminalByName.get(terminalText)?.id ?? null}
                onpick={(id) => (terminalText = tName(id))}
                placeholder="Search Terminals"
                ariaLabel="Terminal"
              />
            </div>
          {/if}
          <div class="space-y-1.5">
            <Label class={MICRO}>Commodity</Label>
            <SearchSelect
              items={commodityItems}
              value={commodityByName.get(commodityText)?.id ?? null}
              onpick={(id) => (commodityText = cName(id))}
              placeholder="Search commodities"
              ariaLabel="Commodity"
            />
          </div>
          <div class={kind === "write_off" ? "grid grid-cols-1 gap-2" : "grid grid-cols-3 gap-2"}>
            <div class="space-y-1.5">
              <Label for="trade-scu" class={MICRO}>SCU</Label>
              <Input
                id="trade-scu"
                type="number"
                min="1"
                class="text-right font-mono"
                value={scu ?? ""}
                oninput={(e) => onScu(num(e))}
              />
            </div>
            {#if kind !== "write_off"}
              <div class="space-y-1.5">
                <Label for="trade-price" class={MICRO}>Per SCU</Label>
                <Input
                  id="trade-price"
                  type="number"
                  min="0"
                  step="any"
                  class="text-right font-mono"
                  value={price ?? ""}
                  oninput={(e) => onPrice(num(e))}
                />
              </div>
              <div class="space-y-1.5">
                <Label for="trade-total" class={MICRO}>Total</Label>
                <Input
                  id="trade-total"
                  type="number"
                  min="0"
                  class="text-right font-mono"
                  value={total ?? ""}
                  oninput={(e) => onTotal(num(e))}
                />
              </div>
            {/if}
          </div>
          {#if kind !== "write_off"}
            <div class="space-y-1.5">
              <Label for="trade-fee" class={MICRO}>Cargo auto-load fee</Label>
              <Input
                id="trade-fee"
                type="number"
                min="0"
                step="1"
                class="text-right font-mono"
                value={fee ?? ""}
                oninput={(e) => (fee = num(e))}
              />
            </div>
          {/if}
          <div class="space-y-1.5">
            <p class={MICRO}>Environment</p>
            <Segmented options={ENVS} bind:value={environment} label="Environment" />
          </div>
          <div class="flex flex-wrap items-center gap-2 pt-1">
            <Button type="submit" disabled={saving}>{editing ? "Save" : "Log Trade"}</Button>
            {#if editing}
              {#if confirmDelete}
                <span class="text-sm">
                  Delete this Trade?{editing && isOnUex(editing)
                    ? " It's also removed from UEX"
                    : ""}
                </span>
                <Button type="button" variant="destructive" onclick={remove}>Yes</Button>
                <Button type="button" variant="ghost" onclick={() => (confirmDelete = false)}>
                  No
                </Button>
              {:else}
                <Button
                  type="button"
                  variant="ghost"
                  class="text-destructive"
                  onclick={() => (confirmDelete = true)}
                >
                  Delete
                </Button>
                <Button type="button" variant="ghost" onclick={reset}>Cancel</Button>
              {/if}
            {/if}
          </div>
        </form>
      {/if}
    </Panel>
    {#if openRuns.length}
      <Panel title="Open holds" class="mt-4">
        {#each openRuns as r (runKey(r))}
          <div class="border-b px-4 py-2 text-sm last:border-b-0">
            <div class="font-medium">{shipById.get(r.shipId)?.name ?? ""}</div>
            {#each r.hold as h (h.commodityId)}
              <div class="flex justify-between gap-2 {MICRO}">
                <span>{cName(h.commodityId)}</span>
                <span class="font-mono">{h.scu.toLocaleString()} SCU</span>
              </div>
            {/each}
          </div>
        {/each}
      </Panel>
    {/if}
  </aside>
</div>
