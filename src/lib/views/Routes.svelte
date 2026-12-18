<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import {
    commands,
    type Commodity_Serialize as Commodity,
    type CurrentTerminal,
    type Limit,
    type Route_Serialize as Route,
    type RouteGroup_Serialize as RouteGroup,
    type RouteSort,
    type Ship_Serialize as Ship,
    type Terminal_Serialize as Terminal,
    type Vehicle_Serialize as Vehicle,
  } from "#lib/bindings.js";
  import { app, openInLedger, openInMarket } from "#lib/app.svelte.js";
  import { age } from "#lib/age.js";
  import { STALE_S, scu } from "#lib/market.js";
  import { jumpTo, shortMoney, vsAvg } from "#lib/routes.js";
  import { cn } from "#lib/utils.js";
  import { Badge, badgeVariants } from "#lib/components/ui/badge/index.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import { Input } from "#lib/components/ui/input/index.js";
  import { Label } from "#lib/components/ui/label/index.js";
  import SearchSelect from "#lib/components/SearchSelect.svelte";
  import * as Table from "#lib/components/ui/table/index.js";
  import {
    FILTER_BAR,
    MICRO,
    Panel,
    Priced,
    RISK_TAG,
    SELECTED,
    Segmented,
    Tip,
  } from "#lib/components/readout/index.js";
  import ShipForm from "#lib/views/ShipForm.svelte";

  /** Rows: one per commodity and Buy Terminal. */
  const TOP = 20;
  const SYSTEMS = ["All", "Stanton", "Pyro", "Nyx"].map((s) => ({ value: s, label: s }));
  const SORTS: { value: RouteSort; label: string }[] = [
    { value: "expectedProfit", label: "Expected Profit" },
    { value: "roi", label: "ROI" },
    { value: "margin", label: "Margin" },
    { value: "plannedAmount", label: "Planned amount" },
  ];

  // Ship, budget, star system, From and Legal only are remembered between starts.
  const PREFS = "routes.prefs";
  const prefs: {
    shipId?: number;
    budget?: number | null;
    system?: string;
    legalOnly?: boolean;
    from?: From;
  } = JSON.parse(localStorage.getItem(PREFS) ?? "{}");
  let shipId = $state<number | null>(prefs.shipId ?? null);
  let budget = $state<number | null>(prefs.budget ?? null);
  let system = $state(prefs.system ?? "All");
  let legalOnly = $state(prefs.legalOnly ?? false);
  /** Buy Terminal filter: any, where the player is (Auto), or a Terminal picked by hand. */
  type From = "any" | "auto" | number;
  let from = $state<From>(prefs.from ?? "auto");
  $effect(() =>
    localStorage.setItem(PREFS, JSON.stringify({ shipId, budget, system, legalOnly, from })),
  );
  const FROM_MODES = [
    { value: "any", label: "Any" },
    { value: "auto", label: "Auto", hint: "The Terminal from your latest screenshot" },
  ] as const;
  /** The newer of the latest confirmed Scan and Trade; null = not known yet. */
  let here = $state<CurrentTerminal | null>(null);
  const fromId = $derived(
    from === "any" ? null : from === "auto" ? (here?.terminalId ?? null) : from,
  );

  let sort = $state<RouteSort>("expectedProfit");

  let ships = $state<Ship[]>([]);
  let vehicles = $state<Vehicle[]>([]);
  let terminals = $state<Terminal[]>([]);
  let commodities = $state<Commodity[]>([]);
  let rows = $state<RouteGroup[]>([]);
  let error = $state("");
  let loading = $state(false);
  /** "new": adding a Ship; "capacity": giving the picked Ship a capacity. */
  let shipForm = $state<"new" | "capacity" | null>(null);

  const terminalById = $derived(new Map(terminals.map((t) => [t.id, t])));
  const terminalItems = $derived(
    terminals.map((t) => ({ id: t.id, label: t.fullName, hint: t.location })),
  );
  const commodityById = $derived(new Map(commodities.map((c) => [c.id, c])));
  const ship = $derived(ships.find((s) => s.id === shipId) ?? ships[0]);

  const rowKey = (r: Route) => `${r.commodityId}:${r.buyTerminalId}`;
  /** The picked row, and which of its places to sell the detail shows (null: the row's). */
  let picked = $state<{ row: string; sell: number | null } | null>(null);
  const group = $derived(picked ? rows.find((g) => rowKey(g.best) === picked?.row) : undefined);
  const selected = $derived(
    group &&
      ([group.best, ...group.others].find((r) => r.sellTerminalId === picked?.sell) ?? group.best),
  );

  async function loadShips() {
    [ships, vehicles] = await Promise.all([commands.listShips(), commands.listVehicles()]);
  }

  let request = 0;
  async function loadRoutes() {
    const s = ship;
    if (!s?.capacityScu) {
      rows = [];
      return;
    }
    const mine = ++request;
    loading = true;
    error = "";
    try {
      const q = {
        capacityScu: s.capacityScu,
        shipContainers: s.containerSizes,
        budget: budget && budget > 0 ? budget : null,
        starSystem: system === "All" ? null : system,
        sort,
        limit: TOP,
        legalOnly,
        buyTerminalId: fromId,
      } satisfies Parameters<typeof commands.listRoutes>[0];
      const got = await commands.listRoutes(q);
      if (mine === request) rows = got;
    } catch (e) {
      error = String(e);
    } finally {
      if (mine === request) loading = false;
    }
  }

  // Reload when an input changes or a sync brought new prices; only while the tab shows
  // (hidden tabs stay mounted).
  $effect(() => {
    void [ship, budget, system, legalOnly, fromId, sort, app.status?.pricesLoadedAt];
    if (app.tab !== "routes") return;
    void loadRoutes();
  });

  async function loadHere() {
    try {
      here = await commands.currentTerminal();
    } catch (e) {
      error = String(e);
    }
  }
  // A Trade saved in the Ledger sends no event: look again whenever the tab shows.
  $effect(() => {
    if (app.tab === "routes") void loadHere();
  });

  let now = $state(Date.now());
  onMount(() => {
    const unlisten = listen("scans-changed", () => void loadHere());
    void (async () => {
      try {
        [terminals, commodities] = await Promise.all([
          commands.listTerminals(),
          commands.listCommodities(),
          loadShips(),
        ]);
      } catch (e) {
        error = String(e);
      }
    })();
    const timer = setInterval(() => (now = Date.now()), 60_000);
    return () => {
      clearInterval(timer);
      void unlisten.then((f) => f());
    };
  });

  const money = (v: number | null) => (v == null ? "" : `¤${Math.round(v).toLocaleString()}`);
  const price = (v: number | null) =>
    v == null ? "" : `¤${v.toLocaleString(undefined, { maximumFractionDigits: 2 })}`;
  const pct = (v: number | null) => (v == null ? "" : `${Math.round(v * 100)}%`);
  const fresh = (at: number) => now / 1000 - at <= STALE_S;
  const tName = (id: number) => terminalById.get(id)?.fullName ?? `Terminal ${id}`;
  const cName = (id: number) => commodityById.get(id)?.name ?? `Commodity ${id}`;
  const jump = (r: Route) =>
    jumpTo(
      terminalById.get(r.buyTerminalId)?.starSystem,
      terminalById.get(r.sellTerminalId)?.starSystem,
    );
  const demandNote = (r: Route) =>
    r.demandUnknown ? "Demand ?" : r.demandIsTypical ? "typical Demand" : "";
  /** The bar under each Expected Profit shows it against the best row's. */
  const topProfit = $derived(Math.max(1, ...rows.map((g) => g.best.expectedProfit ?? 0)));
  const bar = (v: number | null) => Math.max(6, ((v ?? 0) / topProfit) * 100);
  const sortLabel = $derived(SORTS.find((s) => s.value === sort)?.label ?? "");
  const heading = $derived(
    rows.length ? `Routes // ${rows.length === TOP ? "top " : ""}${rows.length}` : "Routes",
  );

  const LIMITS: Record<Limit, string> = {
    capacity: "your Ship's capacity",
    budget: "your budget",
    stock: "the Stock at the Buy Terminal",
    demand: "the Demand at the Sell Terminal",
  };
</script>

{#snippet legend()}
  One row per commodity and Buy Terminal · <span class="text-primary">●</span> under 6 h · ○ older · ▪
  limited by Stock · Expected Profit = planned SCU × Margin, before any loss · prices crowdsourced on
  UEX
{/snippet}

{#snippet demandTip(r: Route)}
  {#if r.demandUnknown}
    <Tip tip="Demand unknown: this Terminal reports none, so it doesn't limit the Planned amount.">
      Demand ?
    </Tip>
  {:else if r.demandIsTypical}
    <Tip
      tip="This Terminal's current Demand isn't reported, so UEX's average Demand is used. It still limits the Planned amount."
    >
      typical Demand
    </Tip>
  {/if}
{/snippet}

{#snippet badges(r: Route)}
  {#if r.illegal}<Badge variant="destructive" class={RISK_TAG}>! illegal</Badge>{/if}
  {#if r.volatile}<Badge variant="destructive" class={RISK_TAG}>! volatile</Badge>{/if}
{/snippet}

{#snippet jumpTag(r: Route)}
  {@const sellSystem = jump(r)}
  {#if sellSystem}
    <Tip
      class={cn(badgeVariants({ variant: "outline" }), RISK_TAG, "align-middle")}
      tip="Needs a jump to another star system"
    >
      → {sellSystem}
    </Tip>
  {/if}
{/snippet}

<div class="space-y-4">
  <div class={FILTER_BAR}>
    <div class="space-y-1.5">
      <Label for="route-ship" class={MICRO}>Ship</Label>
      <div class="flex gap-2">
        {#if ships.length}
          <!-- Same look as the Input component; there's no house select yet. -->
          <select
            id="route-ship"
            class="block h-8 rounded-md border border-input bg-background px-2 text-sm"
            value={ship?.id}
            onchange={(e) => ((shipId = Number(e.currentTarget.value)), (shipForm = null))}
          >
            {#each ships as s (s.id)}
              <option value={s.id}>
                {s.name}{s.capacityScu ? ` · ${s.capacityScu.toLocaleString()} SCU` : ""}
              </option>
            {/each}
          </select>
        {/if}
        <Button size="sm" variant="outline" onclick={() => (shipForm = "new")}>Add Ship</Button>
      </div>
    </div>
    <div class="space-y-1.5">
      <Label for="route-budget" class={MICRO}>Budget (aUEC)</Label>
      <Input
        id="route-budget"
        type="number"
        min="0"
        class="h-8 w-40"
        placeholder="no limit"
        value={budget ?? ""}
        onchange={(e) => (budget = e.currentTarget.value ? Number(e.currentTarget.value) : null)}
      />
    </div>
    <div class="space-y-1.5">
      <p class={MICRO}>System</p>
      <Segmented options={SYSTEMS} bind:value={system} label="Star system" />
    </div>
    <div class="space-y-1.5">
      <p class={MICRO}>From</p>
      <div class="flex items-center gap-2">
        <Segmented
          options={FROM_MODES}
          value={typeof from === "number" ? "picked" : from}
          label="Buy Terminal"
          onchange={(v) => v !== "picked" && (from = v)}
        />
        <SearchSelect
          items={terminalItems}
          value={fromId}
          onpick={(id) => (from = id ?? "auto")}
          placeholder={from === "auto" ? "Location unknown" : "Pick a Terminal"}
          ariaLabel="Buy at Terminal"
          class="w-64"
        />
        {#if from === "auto" && here}
          <span class="text-xs text-muted-foreground">{age(here.at, now)}</span>
        {/if}
      </div>
    </div>
    <div class="space-y-1.5">
      <p class={MICRO}>Filter</p>
      <div class="inline-flex rounded-md border p-0.5">
        <Button
          size="sm"
          variant={legalOnly ? "secondary" : "ghost"}
          class={legalOnly ? "text-primary" : ""}
          aria-pressed={legalOnly}
          onclick={() => (legalOnly = !legalOnly)}
        >
          Legal only
        </Button>
      </div>
    </div>
    <div class="ml-auto space-y-1.5">
      <p class={MICRO}>Sort</p>
      <Segmented options={SORTS} bind:value={sort} label="Sort by" />
    </div>
  </div>

  {#if shipForm === "new" || (!ships.length && shipForm !== "capacity")}
    <div class="max-w-2xl space-y-2">
      <p class="text-sm text-muted-foreground">
        {ships.length ? "Add a Ship." : "Add your Ship: Routes plan for its cargo capacity."}
      </p>
      <ShipForm
        {vehicles}
        onsaved={async (id) => {
          shipForm = null;
          shipId = id;
          await loadShips();
        }}
        oncancel={() => (shipForm = null)}
      />
    </div>
  {:else if ship && !ship.capacityScu}
    <div class="max-w-2xl space-y-2">
      <p class="text-sm">
        UEX doesn't know the cargo capacity of {ship.modelName ?? ship.name}. Enter it to see
        Routes.
      </p>
      {#key ship.id}
        <ShipForm
          {ship}
          {vehicles}
          onsaved={async () => {
            shipForm = null;
            await loadShips();
          }}
          oncancel={() => (shipForm = null)}
        />
      {/key}
    </div>
  {:else if ship}
    <div class="grid gap-6 xl:grid-cols-[minmax(0,1fr)_26rem]">
      <Panel title={heading} footer={rows.length ? legend : undefined}>
        {#snippet right()}
          {#if error}<span class="tracking-normal text-destructive normal-case">{error}</span>
          {:else if loading}<span class="text-primary motion-safe:animate-pulse">Loading…</span>
          {:else}Sort: <span class="text-foreground">{sortLabel}</span>{/if}
        {/snippet}
        {#if rows.length === 0 && !loading}
          <p class="px-4 py-10 text-center text-muted-foreground">
            {#if fromId != null}
              No profitable Route from {from === "auto" ? "here" : tName(fromId)}{system === "All"
                ? ""
                : ` in ${system}`}.
              <Button size="sm" variant="outline" class="ml-2" onclick={() => (from = "any")}>
                Show all
              </Button>
            {:else}
              No profitable Route{system === "All" ? "" : ` in ${system}`} with the prices loaded.
            {/if}
          </p>
        {:else}
          <Table.Root>
            <Table.Header>
              <Table.Row class="hover:bg-transparent">
                <Table.Head class="h-9 w-36 pl-4 text-right {MICRO}">Exp. Profit</Table.Head>
                <Table.Head class="h-9 pl-5 {MICRO}">Commodity</Table.Head>
                <Table.Head class="h-9 {MICRO}">▸ Buy at</Table.Head>
                <Table.Head class="h-9 {MICRO}">
                  <span class="text-readout">▸</span> Sell at
                </Table.Head>
                <Table.Head class="h-9 pl-4 text-right {MICRO}">SCU</Table.Head>
                <Table.Head class="h-9 pr-4 pl-4 text-right {MICRO}">ROI</Table.Head>
              </Table.Row>
            </Table.Header>
            <Table.Body>
              {#each rows as g, i (rowKey(g.best))}
                {@const r = g.best}
                {@const on = picked?.row === rowKey(r)}
                {@const dup = i > 0 && rows[i - 1].best.commodityId === r.commodityId}
                <Table.Row
                  class="cursor-pointer border-white/[0.06] hover:bg-white/[0.03] {on
                    ? SELECTED
                    : ''}"
                  aria-selected={on}
                  onclick={() => (picked = { row: rowKey(r), sell: null })}
                >
                  <Table.Cell class="py-3 pl-4 text-right align-top">
                    <span
                      class="font-mono text-lg leading-6 font-semibold text-readout tabular-nums"
                    >
                      {shortMoney(r.expectedProfit)}
                    </span>
                    <span class="mt-1.5 ml-auto block h-[3px] w-24 bg-white/[0.06]">
                      <span
                        class="ml-auto block h-full bg-readout/60"
                        style="width: {bar(r.expectedProfit)}%"
                      ></span>
                    </span>
                  </Table.Cell>
                  <Table.Cell class="py-3 pl-5 align-top whitespace-normal">
                    <span
                      class="leading-6 {dup
                        ? 'font-normal text-muted-foreground'
                        : 'text-[15px] font-semibold'}"
                    >
                      {dup ? "↳ " : ""}{cName(r.commodityId)}
                    </span>
                    {#if r.illegal || r.volatile}
                      <span class="mt-1 flex gap-1">{@render badges(r)}</span>
                    {/if}
                  </Table.Cell>
                  <Table.Cell class="py-3 align-top whitespace-normal">
                    <div class="border-l-2 border-white/15 pl-3">
                      <span class="leading-6 font-medium">{tName(r.buyTerminalId)}</span>
                      <span class="block font-mono text-[11px] leading-5 text-muted-foreground">
                        <Priced value={r.buyPrice} at={r.buySeenAt} scan={r.buyFromScan} {now} />
                        {#if r.containerFit === "smallBoxes"}
                          ·
                          <Tip
                            tip="The largest container this Buy Terminal sells, smaller than your Ship's largest."
                          >
                            {r.buyBoxMax} SCU boxes
                          </Tip>
                        {:else if r.containerFit === "noneFits"}
                          ·
                          <Tip
                            tip="Even the smallest container this Buy Terminal sells is larger than your Ship's largest."
                          >
                            no box fits
                          </Tip>
                        {/if}
                      </span>
                    </div>
                  </Table.Cell>
                  <Table.Cell class="py-3 align-top whitespace-normal">
                    <div class="border-l-2 border-readout/50 pl-3">
                      <span class="leading-6 font-medium">{tName(r.sellTerminalId)}</span>
                      {@render jumpTag(r)}
                      <span class="block font-mono text-[11px] leading-5 text-muted-foreground">
                        <Priced value={r.sellPrice} at={r.sellSeenAt} scan={r.sellFromScan} {now} />
                        {#if r.demandUnknown || r.demandIsTypical}
                          · {@render demandTip(r)}
                        {/if}
                        {#if g.others.length}
                          ·
                          <Tip
                            class="text-readout"
                            tip="{g.others.length} other Sell Terminal{g.others.length === 1
                              ? ''
                              : 's'} for this commodity from this Buy Terminal. Select the row to compare them."
                          >
                            +{g.others.length} more
                          </Tip>
                        {/if}
                      </span>
                    </div>
                  </Table.Cell>
                  <Table.Cell class="py-3 pl-4 text-right align-top">
                    <span class="font-mono leading-6 tabular-nums">
                      {r.plannedScu.toLocaleString()}
                    </span>
                    <span
                      class="block font-mono text-[11px] leading-5 {r.limit === 'stock'
                        ? 'text-foreground'
                        : 'text-muted-foreground'}"
                    >
                      {#if r.limit === "stock"}
                        <Tip tip="Planned amount limited by the Stock at the Buy Terminal.">
                          Stock {scu(r.stockScu)} ▪
                        </Tip>
                      {:else}
                        Stock {scu(r.stockScu)}
                      {/if}
                    </span>
                  </Table.Cell>
                  <Table.Cell
                    class="py-3 pr-4 pl-4 text-right align-top font-mono leading-6 tabular-nums"
                  >
                    {pct(r.roi)}
                  </Table.Cell>
                </Table.Row>
              {/each}
            </Table.Body>
          </Table.Root>
        {/if}
      </Panel>

      <aside class="space-y-4 xl:sticky xl:top-0 xl:self-start">
        {#if group && selected}
          {@const r = selected}
          <Panel title="Route detail" class="bg-card text-sm">
            <div class="space-y-4 p-4">
              <div class="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  class="text-lg font-semibold hover:underline"
                  title="Show in the Market"
                  onclick={() => openInMarket("commodity", r.commodityId)}
                >
                  {cName(r.commodityId)}
                </button>
                {@render badges(r)}
              </div>
              <div class="grid grid-cols-3 divide-x border-y">
                <div class="px-3 py-2">
                  <p class={MICRO}>Exp. Profit</p>
                  <p class="font-mono text-lg font-semibold text-readout tabular-nums">
                    {money(r.expectedProfit)}
                  </p>
                </div>
                <div class="px-3 py-2">
                  <p class={MICRO}>Cost</p>
                  <p class="font-mono text-base leading-7 tabular-nums">{money(r.cost)}</p>
                </div>
                <div class="px-3 py-2">
                  <p class={MICRO}>ROI</p>
                  <p class="font-mono text-base leading-7 tabular-nums">{pct(r.roi)}</p>
                </div>
              </div>
              {#if ship && r.buyPrice != null}
                {@const buyPrice = r.buyPrice}
                <Button
                  variant="outline"
                  size="sm"
                  onclick={() =>
                    openInLedger({
                      shipId: ship.id,
                      terminalId: r.buyTerminalId,
                      commodityId: r.commodityId,
                      price: buyPrice,
                      scu: r.plannedScu,
                    })}
                >
                  Log Buy
                </Button>
              {/if}
              <p class="font-mono text-xs text-muted-foreground">
                {r.plannedScu.toLocaleString()} SCU · Margin {price(r.margin)} per SCU
                <span class="block">Limited by {LIMITS[r.limit]}</span>
              </p>
              {#each [{ kind: "buy", id: r.buyTerminalId, p: r.buyPrice, at: r.buySeenAt, scan: r.buyFromScan, vs: r.buyVsAvg }, { kind: "sell", id: r.sellTerminalId, p: r.sellPrice, at: r.sellSeenAt, scan: r.sellFromScan, vs: r.sellVsAvg }] as const as s (s.kind)}
                <div
                  class="space-y-0.5 border-l-2 pl-3 {s.kind === 'buy'
                    ? 'border-white/20'
                    : 'border-readout'}"
                >
                  <p class={MICRO}>
                    <span class={s.kind === "sell" ? "text-readout" : ""}>▸</span>
                    {s.kind === "buy" ? "Buy at" : "Sell at"}
                  </p>
                  <button
                    type="button"
                    class="text-left text-[15px] font-medium hover:underline"
                    title="Show everything this Terminal trades"
                    onclick={() => openInMarket("terminal", s.id)}
                  >
                    {tName(s.id)}
                  </button>
                  {#if s.kind === "sell"}{@render jumpTag(r)}{/if}
                  <p class="font-mono text-xs text-muted-foreground">
                    <span class="text-foreground">{price(s.p)}</span>
                    ·
                    {s.kind === "buy"
                      ? `Stock ${scu(r.stockScu)} SCU`
                      : r.demandUnknown
                        ? "Demand unknown"
                        : `Demand ${scu(r.demandScu)} SCU${r.demandIsTypical ? " (typical)" : ""}`}
                    ·
                    <span class={fresh(s.at) ? "font-medium text-primary" : ""}>
                      {fresh(s.at) ? "●" : "○"}
                      {age(s.at, now)}
                    </span>
                    {#if s.scan}· your Scan{/if}
                  </p>
                  <p class="text-xs text-muted-foreground">
                    {terminalById.get(s.id)?.location}
                    {#if s.vs != null}· {vsAvg(s.vs)}{/if}
                  </p>
                </div>
              {/each}
              {#if r.volatile}
                <p
                  class="rounded-md border-l-2 border-destructive bg-destructive/10 px-3 py-2 text-xs"
                >
                  ! Volatile: it can explode in quantum travel or decay over time.
                </p>
              {/if}
              {#if r.containerFit === "noneFits"}
                <p
                  class="rounded-md border-l-2 border-destructive bg-destructive/10 px-3 py-2 text-xs"
                >
                  ! Even the smallest box this Terminal sells is larger than your Ship's largest.
                </p>
              {:else if r.containerFit === "smallBoxes"}
                <p class="border-l-2 border-white/15 pl-3 text-xs text-muted-foreground">
                  The Buy Terminal sells boxes up to {r.buyBoxMax} SCU, smaller than your Ship takes:
                  loading takes longer.
                </p>
              {/if}
              {#if r.sellBoxLimit}
                <p class="border-l-2 border-white/15 pl-3 text-xs text-muted-foreground">
                  The Sell Terminal takes boxes up to {r.sellBoxLimit} SCU.
                </p>
              {/if}
            </div>
          </Panel>

          {#if group.others.length}
            <Panel
              title="Sell options from {tName(group.best.buyTerminalId)}"
              class="bg-card text-sm"
            >
              {#snippet right()}{group.others.length + 1}{/snippet}
              <div class="space-y-0.5 p-1.5">
                {#each [group.best, ...group.others] as o, i (o.sellTerminalId)}
                  {@const cur = o.sellTerminalId === r.sellTerminalId}
                  <button
                    type="button"
                    class="flex w-full items-center gap-3 rounded-sm px-3 py-2 text-left hover:bg-white/[0.03] {cur
                      ? SELECTED
                      : ''}"
                    aria-current={cur}
                    onclick={() => picked && (picked = { ...picked, sell: o.sellTerminalId })}
                  >
                    <span class="w-6 font-mono text-[11px] text-muted-foreground">
                      {String(i + 1).padStart(2, "0")}
                    </span>
                    <span class="min-w-0 flex-1">
                      <span class="font-medium">{tName(o.sellTerminalId)}</span>
                      {#if i === 0}<span class="ml-1 {MICRO}">in row</span>{/if}
                      <span class="block font-mono text-[11px] text-muted-foreground">
                        <Priced
                          value={o.sellPrice}
                          at={o.sellSeenAt}
                          scan={o.sellFromScan}
                          {now}
                          tips={false}
                        />
                        {#if demandNote(o)}· {demandNote(o)}{/if}
                        {#if jump(o)}· → {jump(o)}{/if}
                      </span>
                    </span>
                    <span class="font-mono text-readout tabular-nums">
                      {shortMoney(o.expectedProfit)}
                    </span>
                  </button>
                {/each}
              </div>
            </Panel>
          {/if}
        {:else if rows.length}
          <Panel title="Route detail">
            <p class="py-10 text-center {MICRO} text-xs">Pick a row to see its details</p>
          </Panel>
        {/if}
      </aside>
    </div>
  {/if}
</div>
