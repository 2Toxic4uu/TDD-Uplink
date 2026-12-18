<script lang="ts" module>
  // UEX numbers the levels 1–7.
  export const LEVELS = [
    "Out of Stock",
    "Very Low Inventory",
    "Low Inventory",
    "Medium Inventory",
    "High Inventory",
    "Very High Inventory",
    "Max Inventory",
  ];

  /** "" or a non-number clears the field. */
  export function int(value: string): number | null {
    const n = Number.parseInt(value.replace(/[^\d]/g, ""), 10);
    return Number.isFinite(n) ? n : null;
  }
</script>

<script lang="ts">
  import {
    commands,
    type Commodity_Serialize as Commodity,
    type ObservationRow_Serialize as ObservationRow,
    type ScanSummary_Serialize as ScanSummary,
  } from "#lib/bindings.js";
  import type { VisitRow } from "#lib/scan-groups.js";
  import { age } from "#lib/age.js";
  import { Badge } from "#lib/components/ui/badge/index.js";
  import { MICRO, RISK_TAG, visitRowClass } from "#lib/components/readout/index.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import SearchSelect from "#lib/components/SearchSelect.svelte";
  import * as Table from "#lib/components/ui/table/index.js";

  let {
    rows,
    scans,
    commodities,
    selectedKey,
    onselect,
    onchange,
    isPicked,
    ondelete,
  }: {
    rows: VisitRow[];
    scans: ScanSummary[];
    commodities: Commodity[];
    selectedKey: string | null;
    onselect: (row: VisitRow) => void;
    /** Called after an edit of a Scan's row, with that Scan's id. */
    onchange: (scanId: number) => void;
    /** Is this Scan ticked for sending? */
    isPicked: (s: ScanSummary) => boolean;
    /** Delete one row (a duplicate, a repeated read or a misread) of a Scan. */
    ondelete: (scanId: number, position: number) => void;
  } = $props();

  // Same look as the Input component; there's no house select yet.
  const select =
    "h-8 rounded-md border border-input bg-background px-2 text-sm aria-invalid:border-destructive";
  const commodityItems = $derived(
    commodities.map((c) => ({ id: c.id, label: c.name, hint: c.code })),
  );
  const number = `${select} w-24 text-right font-mono`;
  /** Read-only look of a field: same box, no border, so a row doesn't jump when it opens. */
  const text = "flex min-h-8 items-center border border-transparent px-2 text-sm";

  // The Market table's header look. Sticky sits on the cells, with the line as a shadow: a
  // collapsed row border stays behind when the header sticks. The fill is the Panel's
  // bg-card/40 made opaque, so rows can't show through.
  const head = `sticky top-0 z-10 h-9 bg-[color-mix(in_oklab,var(--card)_40%,var(--background))] shadow-[inset_0_-1px_0_var(--border)] ${MICRO}`;

  let error = $state("");
  let scroller = $state<HTMLElement>();
  // Another Visit starts at the top of its table; a $derived so reloads of the same Visit
  // (a new `scans` array after every edit) don't reset it.
  const visitId = $derived(scans[0]?.id);
  $effect(() => {
    void visitId;
    if (scroller) scroller.scrollTop = 0;
  });

  /**
   * Scrolls a row to the middle of the table, instantly. At xl the table is its own scroll
   * area: scroll only that, so the page doesn't jump. Narrower, the page scrolls.
   */
  export function scrollToRow(rowKey: string) {
    const row = scroller?.querySelector<HTMLElement>(`[data-key="${rowKey}"]`);
    if (!scroller || !row) return;
    if (scroller.scrollHeight > scroller.clientHeight) {
      const box = scroller.getBoundingClientRect();
      const r = row.getBoundingClientRect();
      scroller.scrollTop += r.top + r.height / 2 - (box.top + box.height / 2);
    } else row.scrollIntoView({ behavior: "instant", block: "center" });
  }

  const scanOf = (id: number) => scans.find((s) => s.id === id);
  /** Queued and sent Scans are read-only (the store refuses edits too). */
  const lockedScan = (s: ScanSummary | undefined) =>
    s?.sendState === "queued" || s?.sendState === "sent";

  const sections = $derived(
    [
      { title: "Buy", tab: "buy" },
      { title: "Local Market Value", tab: "sell" },
      { title: "Tab unknown", tab: null },
    ]
      .map((p) => ({ ...p, list: rows.filter((r) => r.tab === p.tab) }))
      .filter((p) => p.list.length > 0),
  );

  async function editRow(v: VisitRow, change: Partial<ObservationRow>) {
    const r = { ...v.row, ...change };
    error = "";
    try {
      await commands.editObservation(v.scanId, v.row.position, {
        commodityId: r.commodityId,
        scu: r.scu,
        level: r.level,
        price: r.price,
      });
    } catch (e) {
      error = String(e);
    }
    onchange(v.scanId);
  }

  const complete = (r: ObservationRow) =>
    r.commodityId != null && r.scu != null && r.level != null && r.price != null;

  async function confirmRow(v: VisitRow) {
    error = "";
    try {
      await commands.confirmObservation(v.scanId, v.row.position);
    } catch (e) {
      error = String(e);
    }
    onchange(v.scanId);
  }

  // The same 2x / 1/2 rule that flags the price in Rust (`FLAGGED` in store.rs).
  const farOff = (r: ObservationRow) =>
    r.uexPrice != null && r.price != null && (r.price > 2 * r.uexPrice || r.price * 2 < r.uexPrice);

  /**
   * Rows that won but were read again later in the Visit (a duplicate of theirs exists). The
   * player may delete a bad first read so the later one is sent instead (#37).
   */
  const repeated = $derived(
    new Set(rows.filter((r) => r.row.duplicate).map((r) => `${r.tab}:${r.row.commodityId}`)),
  );
  const isRepeated = (v: VisitRow) =>
    !v.row.duplicate && v.row.commodityId != null && repeated.has(`${v.tab}:${v.row.commodityId}`);

  const commodityName = (cid: number | null) => commodities.find((c) => c.id === cid)?.name ?? "";

  function key(e: KeyboardEvent, v: VisitRow) {
    // Only when the row itself has focus, so typing in a field isn't hijacked.
    if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
      e.preventDefault();
      onselect(v);
    }
  }
</script>

{#if error}<p class="text-sm text-destructive">{error}</p>{/if}
<!-- Table.Root's own wrapper clips overflow, which would break the sticky header: undo that. -->
<div
  bind:this={scroller}
  class="xl:min-h-0 xl:flex-1 xl:overflow-y-auto [&_[data-slot=table-container]]:overflow-visible"
>
  <Table.Root>
    <Table.Header class="[&_tr]:border-b-0">
      <Table.Row class="hover:bg-transparent">
        <Table.Head class={head}>Commodity</Table.Head>
        <Table.Head class={head}>Level</Table.Head>
        <Table.Head class="{head} pl-4 text-right">SCU</Table.Head>
        <Table.Head class="{head} pl-4 text-right">Price</Table.Head>
        <Table.Head class={head} title="Screenshot number in this Visit (1 = oldest)">#</Table.Head>
        <Table.Head class={head}></Table.Head>
      </Table.Row>
    </Table.Header>
    <Table.Body>
      {#each sections as part (part.title)}
        <Table.Row class="hover:bg-transparent">
          <Table.Cell colspan={6} class="font-medium">{part.title}</Table.Cell>
        </Table.Row>
        {#each part.list as v (v.key)}
          {@const src = scanOf(v.scanId)}
          {@const locked = lockedScan(src)}
          <!-- Fields only where they're needed: the selected row, flagged rows, empty cells. -->
          {@const open = !locked && (v.key === selectedKey || v.row.flagged)}
          <Table.Row
            data-key={v.key}
            tabindex={0}
            aria-selected={v.key === selectedKey}
            class="cursor-pointer {visitRowClass(v.row, v.key === selectedKey)}"
            onclick={() => onselect(v)}
            onkeydown={(e: KeyboardEvent) => key(e, v)}
          >
            <Table.Cell>
              {#if open || (!locked && v.row.commodityId == null)}<SearchSelect
                  class="w-60"
                  ariaLabel="Commodity"
                  items={commodityItems}
                  disabled={locked}
                  ariaInvalid={v.row.commodityId == null}
                  value={v.row.commodityId}
                  allowEmpty
                  placeholder="Pick…"
                  onpick={(id) => editRow(v, { commodityId: id })}
                />
              {:else}<span class="{text} w-60 font-medium whitespace-normal break-words">
                  {commodityName(v.row.commodityId)}
                </span>{/if}
              {#if v.row.duplicate}
                <Badge variant="destructive" class="{RISK_TAG} mt-1">duplicate</Badge>
              {:else if isRepeated(v)}
                <Badge variant="secondary" class="{RISK_TAG} mt-1">read again</Badge>
              {/if}
              {#if v.row.byHand}
                <div class="mt-1 text-xs text-muted-foreground">added by hand</div>
              {:else if v.row.nameRead && v.row.nameRead.toLowerCase() !== commodityName(v.row.commodityId).toLowerCase()}
                <div class="mt-1 text-xs text-muted-foreground">read "{v.row.nameRead}"</div>
              {/if}
            </Table.Cell>
            <Table.Cell>
              {#if open || (!locked && v.row.level == null)}<select
                  class="{select} w-40"
                  aria-label="Level"
                  disabled={locked}
                  aria-invalid={v.row.level == null}
                  value={v.row.level ?? ""}
                  onchange={(e) => editRow(v, { level: int(e.currentTarget.value) })}
                >
                  <option value="">?</option>
                  {#each LEVELS as name, i (name)}
                    <option value={i + 1}>{name}</option>
                  {/each}
                </select>
              {:else}<span class="{text} w-40">{LEVELS[(v.row.level ?? 0) - 1] ?? ""}</span>{/if}
            </Table.Cell>
            <Table.Cell class="pl-4 text-right">
              {#if open || (!locked && v.row.scu == null)}<input
                  class={number}
                  aria-label="SCU"
                  disabled={locked}
                  aria-invalid={v.row.scu == null}
                  inputmode="numeric"
                  value={v.row.scu?.toLocaleString() ?? ""}
                  onchange={(e) => editRow(v, { scu: int(e.currentTarget.value) })}
                />
              {:else}<span class="{text} w-24 justify-end font-mono">
                  {v.row.scu?.toLocaleString()}
                </span>{/if}
            </Table.Cell>
            <Table.Cell class="pl-4 text-right">
              {#if open || (!locked && v.row.price == null)}<input
                  class={number}
                  aria-label="Price per SCU"
                  disabled={locked}
                  aria-invalid={v.row.price == null}
                  inputmode="numeric"
                  value={v.row.price != null ? `¤${v.row.price.toLocaleString()}` : ""}
                  onchange={(e) => editRow(v, { price: int(e.currentTarget.value) })}
                />
              {:else}<span class="{text} w-24 justify-end font-mono">
                  {v.row.price != null ? `¤${v.row.price.toLocaleString()}` : ""}
                </span>{/if}
              {#if farOff(v.row)}
                <div class="mt-1 text-xs whitespace-nowrap text-muted-foreground">
                  UEX ¤{v.row.uexPrice?.toLocaleString()} · {age(v.row.uexReportedAt)}
                </div>
              {/if}
            </Table.Cell>
            <Table.Cell class="whitespace-nowrap text-muted-foreground">
              #{v.screenshot}
              {#if !v.row.duplicate && src && !locked && !isPicked(src)}
                <span class="ml-1 text-xs">not sent</span>
              {/if}
            </Table.Cell>
            <Table.Cell class="whitespace-nowrap">
              <!-- Signs off a flagged row as read right (#46); a missing value is filled in instead. -->
              {#if v.row.flagged && !locked && complete(v.row)}
                <Button
                  size="sm"
                  variant="ghost"
                  title="The values are right: clear the flag"
                  onclick={(e: MouseEvent) => {
                    e.stopPropagation();
                    void confirmRow(v);
                  }}
                >
                  ✓ Confirm
                </Button>
              {/if}
              <!-- A row without a commodity is usually a misread (a cut-off card): it can go too. -->
              {#if (v.row.duplicate || isRepeated(v) || v.row.commodityId == null) && !locked}
                <Button
                  size="sm"
                  variant="ghost"
                  onclick={(e: MouseEvent) => {
                    e.stopPropagation();
                    ondelete(v.scanId, v.row.position);
                  }}
                >
                  Delete
                </Button>
              {/if}
            </Table.Cell>
          </Table.Row>
        {/each}
      {/each}
    </Table.Body>
  </Table.Root>
</div>
