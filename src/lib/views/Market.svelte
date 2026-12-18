<script lang="ts">
  import { onMount } from "svelte";
  import {
    commands,
    type Commodity_Serialize as Commodity,
    type Price_Serialize as Price,
    type Terminal_Serialize as Terminal,
  } from "#lib/bindings.js";
  import { app } from "#lib/app.svelte.js";
  import { Input } from "#lib/components/ui/input/index.js";
  import { Badge } from "#lib/components/ui/badge/index.js";
  import {
    FILTER_BAR,
    MICRO,
    Panel,
    RISK_TAG,
    SELECTED,
    Segmented,
  } from "#lib/components/readout/index.js";
  import PriceTable, { type PriceRow } from "#lib/views/PriceTable.svelte";

  let terminals = $state<Terminal[]>([]);
  let commodities = $state<Commodity[]>([]);
  let prices = $state<Price[]>([]);
  let error = $state("");

  let mode = $state<"commodity" | "terminal">("commodity");
  const MODES = [
    { value: "commodity", label: "By commodity" },
    { value: "terminal", label: "By Terminal" },
  ] as const;
  const SYSTEMS = ["All", "Stanton", "Pyro", "Nyx"].map((s) => ({ value: s, label: s }));
  let system = $state("All");
  let search = $state("");
  let commodityId = $state<number | null>(null);
  let terminalId = $state<number | null>(null);

  const terminalById = $derived(new Map(terminals.map((t) => [t.id, t])));
  const commodityById = $derived(new Map(commodities.map((c) => [c.id, c])));
  const inSystem = (id: number) => {
    const t = terminalById.get(id);
    return !!t && (system === "All" || t.starSystem === system);
  };
  const shown = $derived(prices.filter((p) => inSystem(p.terminalId)));

  /** Only what has prices in the chosen star system goes in the list. */
  const f = $derived(search.trim().toLowerCase());
  const listed = $derived.by(() => {
    if (mode === "commodity") {
      const ids = new Set(shown.map((p) => p.commodityId));
      return commodities
        .filter((c) => ids.has(c.id) && `${c.name} ${c.code}`.toLowerCase().includes(f))
        .map((c) => ({ id: c.id, name: c.name, sub: c.code, illegal: c.isIllegal }));
    }
    const ids = new Set(shown.map((p) => p.terminalId));
    return terminals
      .filter((t) => ids.has(t.id) && `${t.fullName} ${t.location}`.toLowerCase().includes(f))
      .map((t) => ({ id: t.id, name: t.fullName, sub: t.location, illegal: false }));
  });
  /** The pick, unless the star-system filter hides it: then the hint shows again. */
  const picked = $derived.by(() => {
    const id = mode === "commodity" ? commodityId : terminalId;
    const of = (p: Price) => (mode === "commodity" ? p.commodityId : p.terminalId);
    return id != null && shown.some((p) => of(p) === id) ? id : null;
  });

  const rows = $derived<PriceRow[]>(
    shown
      .filter((p) => (mode === "commodity" ? p.commodityId : p.terminalId) === picked)
      .map((p) => {
        if (mode === "commodity") {
          const t = terminalById.get(p.terminalId);
          return { ...p, name: t?.fullName ?? "", sub: t?.location ?? "" };
        }
        return { ...p, name: commodityById.get(p.commodityId)?.name ?? "", sub: "" };
      }),
  );

  let now = $state(Date.now());

  /** From a Terminal in the commodity table to everything that Terminal trades. */
  function openTerminal(id: number) {
    mode = "terminal";
    terminalId = id;
    search = "";
  }

  async function load() {
    error = "";
    try {
      [terminals, commodities, prices] = await Promise.all([
        commands.listTerminals(),
        commands.listCommodities(),
        commands.listPrices(),
      ]);
    } catch (e) {
      error = String(e);
    }
  }

  // Reload whenever a sync brought new prices or static data.
  let seen: string | undefined;
  $effect(() => {
    const at = `${app.status?.pricesLoadedAt}:${app.status?.staticLoadedAt}`;
    if (at !== seen) {
      seen = at;
      void load();
    }
  });

  // Opened from elsewhere (a Route): show that pick in every star system.
  $effect(() => {
    const p = app.marketPick;
    if (!p) return;
    mode = p.mode;
    if (p.mode === "commodity") commodityId = p.id;
    else terminalId = p.id;
    system = "All";
    search = "";
    app.marketPick = null;
  });

  onMount(() => {
    const timer = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(timer);
  });
</script>

<div class="space-y-3">
  <div class={FILTER_BAR}>
    <div class="space-y-1.5">
      <p class={MICRO}>Show</p>
      <Segmented options={MODES} bind:value={mode} label="Show" onchange={() => (search = "")} />
    </div>
    <div class="space-y-1.5">
      <p class={MICRO}>Star system</p>
      <Segmented options={SYSTEMS} bind:value={system} label="Star system" />
    </div>
    {#if error}<span class="text-sm text-destructive">{error}</span>{/if}
  </div>

  {#if prices.length === 0}
    <p class="text-muted-foreground">
      No prices yet. They load from UEX on start; the status line below shows how it went.
    </p>
  {:else}
    <div class="grid gap-4 lg:grid-cols-[18rem_minmax(0,1fr)]">
      <nav
        class="lg:sticky lg:top-0 lg:max-h-[calc(100vh-8rem)] lg:self-start"
        aria-label={mode === "commodity" ? "Commodities" : "Terminals"}
      >
        <Panel title={mode === "commodity" ? "Commodities" : "Terminals"}>
          <div class="border-b border-white/[0.06] p-2">
            <Input
              bind:value={search}
              placeholder={mode === "commodity" ? "Search commodities" : "Search Terminals"}
            />
          </div>
          <div class="max-h-[calc(100vh-16rem)] space-y-0.5 overflow-y-auto p-1">
            {#each listed as item (item.id)}
              <button
                type="button"
                class="w-full rounded-md px-3 py-1 text-left text-sm hover:bg-white/[0.03] {item.id ===
                picked
                  ? SELECTED
                  : ''}"
                aria-current={item.id === picked}
                onclick={() =>
                  mode === "commodity" ? (commodityId = item.id) : (terminalId = item.id)}
              >
                {#if mode === "commodity"}
                  <span class="flex items-center gap-2">
                    <span class="truncate font-medium">{item.name}</span>
                    {#if item.illegal}<Badge variant="destructive" class={RISK_TAG}>
                        illegal
                      </Badge>{/if}
                    <span class="ml-auto font-mono text-xs text-muted-foreground">{item.sub}</span>
                  </span>
                {:else}
                  <span class="font-medium">{item.name}</span>
                  <span class="block truncate text-xs text-muted-foreground">{item.sub}</span>
                {/if}
              </button>
            {:else}
              <p class="px-3 text-sm text-muted-foreground">Nothing matches.</p>
            {/each}
          </div>
        </Panel>
      </nav>

      <section class="min-w-0">
        {#if picked == null}
          <p class="text-muted-foreground">
            {mode === "commodity"
              ? "Pick a commodity to see where it sells and where to buy it."
              : "Pick a Terminal to see what it trades."}
          </p>
        {:else}
          <!-- Side by side on a wide screen: cheapest place to buy next to the best place to sell. -->
          <div class="grid gap-4 xl:grid-cols-2 xl:items-start">
            <PriceTable
              kind="buy"
              title={mode === "commodity" ? "Where to buy" : "Buy here"}
              nameTitle={mode === "commodity" ? "Terminal" : "Commodity"}
              empty={mode === "commodity"
                ? "No Terminal here sells it."
                : "This Terminal sells nothing to players."}
              {rows}
              {now}
              onopen={mode === "commodity" ? (r) => openTerminal(r.terminalId) : undefined}
            />
            <PriceTable
              kind="sell"
              title={mode === "commodity" ? "Where to sell" : "Sell here"}
              nameTitle={mode === "commodity" ? "Terminal" : "Commodity"}
              empty={mode === "commodity"
                ? "No Terminal here buys it."
                : "This Terminal buys nothing from players."}
              {rows}
              {now}
              onopen={mode === "commodity" ? (r) => openTerminal(r.terminalId) : undefined}
              footnote="Prices are crowdsourced on UEX. Amber ●: reported in the last 6 h."
            />
          </div>
        {/if}
      </section>
    </div>
  {/if}
</div>
