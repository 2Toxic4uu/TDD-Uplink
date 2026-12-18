<script module lang="ts">
  import type { Price_Serialize as Price } from "#lib/bindings.js";
</script>

<script lang="ts">
  import { age } from "#lib/age.js";
  import { STALE_S, scu, sortPrices, type PriceSortCol as Col } from "#lib/market.js";
  import * as Table from "#lib/components/ui/table/index.js";
  import { MICRO, Panel } from "#lib/components/readout/index.js";

  export type PriceRow = Price & { name: string; sub: string };

  let {
    title,
    kind,
    rows,
    nameTitle,
    empty,
    now,
    onopen,
    footnote,
  }: {
    title: string;
    /** "buy": where the player buys (Buy Price, Stock); "sell": where they sell (Sell Price, Demand). */
    kind: "buy" | "sell";
    rows: PriceRow[];
    nameTitle: string;
    empty: string;
    now: number;
    /** Click on a row's name; leave out for plain names. */
    onopen?: (r: PriceRow) => void;
    /** Mono line in the Panel footer. */
    footnote?: string;
  } = $props();

  const price = $derived<"buyPrice" | "sellPrice">(kind === "buy" ? "buyPrice" : "sellPrice");
  const columns = $derived([
    { key: "name", title: nameTitle, right: false },
    { key: price, title: kind === "buy" ? "Buy Price" : "Sell Price", right: true },
    {
      key: kind === "buy" ? "stockScu" : "demandScu",
      title: kind === "buy" ? "Stock" : "Demand",
      right: true,
    },
    { key: "reportedAt", title: "Reported", right: true },
  ] as const);

  /** null: the default, cheapest Buy Price or highest Sell Price first. */
  let picked = $state<{ col: Col; desc: boolean } | null>(null);
  const sort = $derived<{ col: Col; desc: boolean }>(
    picked ?? { col: price, desc: kind === "sell" },
  );

  function sortOn(col: Col) {
    // Numbers start high to low, names A to Z.
    picked = sort.col === col ? { col, desc: !sort.desc } : { col, desc: col !== "name" };
  }

  const shown = $derived(
    sortPrices(
      rows.filter((r) => r[price] != null),
      sort.col,
      sort.desc,
    ),
  );
  const stale = (r: PriceRow) => now / 1000 - r.reportedAt > STALE_S;
</script>

{#snippet foot()}{footnote}{/snippet}

<Panel {title} footer={footnote ? foot : undefined}>
  {#snippet right()}<span class="tabular-nums">{shown.length}</span>{/snippet}
  {#if shown.length === 0}
    <p class="px-4 py-6 text-sm text-muted-foreground">{empty}</p>
  {:else}
    <Table.Root>
      <Table.Header>
        <Table.Row class="hover:bg-transparent">
          {#each columns as c, i (c.key)}
            <Table.Head
              class="h-9 {MICRO} {c.right ? 'pl-6 text-right' : ''} {i === 0 ? 'pl-4' : ''} {i ===
              columns.length - 1
                ? 'pr-4'
                : ''}"
              aria-sort={sort.col === c.key ? (sort.desc ? "descending" : "ascending") : undefined}
            >
              <button
                type="button"
                class="uppercase hover:text-primary"
                onclick={() => sortOn(c.key)}
              >
                {c.title}
                {#if sort.col === c.key}{sort.desc ? "↓" : "↑"}{/if}
              </button>
            </Table.Head>
          {/each}
        </Table.Row>
      </Table.Header>
      <Table.Body>
        {#each shown as r (`${r.terminalId}:${r.commodityId}`)}
          <Table.Row class="border-white/[0.06] hover:bg-white/[0.03]">
            <!-- Long Terminal names wrap so the price columns stay on screen. -->
            <Table.Cell class="py-3 pl-4 align-top whitespace-normal">
              <div
                class="border-l-2 pl-3 {kind === 'sell' ? 'border-readout/50' : 'border-white/15'}"
              >
                {#if onopen}
                  <button
                    type="button"
                    class="text-left hover:underline"
                    title="Show everything this Terminal trades"
                    onclick={() => onopen(r)}
                  >
                    <span class="font-medium">{r.name}</span>
                    <span class="block text-xs text-muted-foreground">{r.sub}</span>
                  </button>
                {:else}
                  <span class="font-medium">{r.name}</span>
                {/if}
              </div>
            </Table.Cell>
            <Table.Cell
              class="py-3 pl-6 text-right align-top font-mono {kind === 'sell'
                ? 'text-readout'
                : ''}"
            >
              ¤{r[price]?.toLocaleString()}
            </Table.Cell>
            <Table.Cell class="py-3 pl-6 text-right align-top font-mono">
              {#if kind === "buy"}
                {r.stockScu?.toLocaleString()}
              {:else if !r.demand}
                ?
              {:else if r.demand.typical}
                <span class="whitespace-nowrap">~{scu(r.demand.scu)} (typical)</span>
              {:else}
                {scu(r.demand.scu)}
              {/if}
            </Table.Cell>
            <Table.Cell
              class="py-3 pr-4 pl-6 text-right align-top text-xs tabular-nums {stale(r)
                ? 'text-muted-foreground'
                : 'font-medium text-primary'}"
              title={new Date(r.reportedAt * 1000).toLocaleString()}
            >
              {stale(r) ? "○" : "●"}
              {age(r.reportedAt, now)}
            </Table.Cell>
          </Table.Row>
        {/each}
      </Table.Body>
    </Table.Root>
  {/if}
</Panel>
