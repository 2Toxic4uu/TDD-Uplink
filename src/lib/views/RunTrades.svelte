<script lang="ts">
  import {
    commands,
    type Run_Serialize as Run,
    type Ship_Serialize as Ship,
    type Trade_Serialize as Trade,
  } from "#lib/bindings.js";
  import { Tooltip } from "bits-ui";
  import { Button, buttonVariants, type ButtonVariant } from "#lib/components/ui/button/index.js";
  import * as Table from "#lib/components/ui/table/index.js";
  import { MICRO, Panel, SELECTED } from "#lib/components/readout/index.js";
  import { isShareable, shareTag } from "#lib/ledger.js";
  import { totalOf } from "#lib/trade.js";

  let {
    run,
    trades,
    editingId,
    canMerge,
    terminalName,
    commodityName,
    money,
    when,
    onload,
    onmark,
    onaddbuy,
    history = false,
    ships = [],
    onchanged,
    onerror,
  }: {
    /** The selected Run; null shows the Unassigned Trades. */
    run: Run | null;
    /** The Trades to list, in the order to show. */
    trades: Trade[];
    editingId: number | null;
    /** An earlier Run of the same Ship exists to merge into. */
    canMerge: boolean;
    terminalName: (id: number | null) => string;
    commodityName: (id: number | null) => string;
    money: (v: number | null | undefined) => string;
    when: (at: number) => string;
    onload: (t: Trade) => void;
    onmark: (id: number, mark: "split" | "merge" | null) => void;
    onaddbuy: () => void;
    /** Shows the History Trades: a plain list, no Assign or Keep actions. */
    history?: boolean;
    ships?: Ship[];
    /** Called after Share, Assign or Keep as history changed Trades. */
    onchanged: () => void | Promise<void>;
    onerror: (message: string) => void;
  } = $props();

  const unassigned = $derived(run == null && !history);
  // Unassigned rows can all be picked; in a Run only the ones that can be shared.
  const pickable = (t: Trade) => (unassigned ? true : !history && isShareable(t));
  let picked = $state<number[]>([]);
  const chosen = $derived(picked.filter((id) => trades.some((t) => t.id === id)));
  let assignShipId = $state<number | null>(null);
  const targetShip = $derived(assignShipId ?? ships[0]?.id ?? null);

  async function act(fn: () => Promise<unknown>) {
    try {
      await fn();
      picked = [];
      await onchanged();
    } catch (e) {
      onerror(String(e));
    }
  }
  const share = (ids: number[]) => act(() => commands.shareTrades(ids));
  const shareableIds = $derived(trades.filter(isShareable).map((t) => t.id));

  const tone = (v: number | null) => (v == null ? "" : v < 0 ? "text-destructive" : "text-readout");
  const holdScu = $derived(run?.hold.reduce((a, h) => a + h.scu, 0) ?? 0);
  const holdCost = $derived(run?.hold.reduce((a, h) => a + (h.cost ?? 0), 0) ?? 0);
</script>

<!-- Not the title attribute: that never shows on keyboard focus. aria-disabled, not disabled:
     a disabled button gets no hover or focus, so its tooltip couldn't open. -->
{#snippet shareButton(
  label: string,
  tip: string,
  onshare: () => void,
  variant: ButtonVariant = "ghost",
  disabled = false,
)}
  <Tooltip.Provider delayDuration={200}>
    <Tooltip.Root>
      <Tooltip.Trigger
        type="button"
        class={[
          buttonVariants({ variant, size: "sm" }),
          "aria-disabled:cursor-not-allowed aria-disabled:opacity-50",
        ]}
        aria-disabled={disabled}
        onclick={(e) => {
          e.stopPropagation(); // the Trade rows open for editing on click
          if (!disabled) onshare();
        }}
      >
        {label}
      </Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content
          sideOffset={4}
          class="z-50 max-w-64 rounded-md border bg-popover px-2 py-1 font-sans text-xs text-popover-foreground shadow-md"
        >
          {tip}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  </Tooltip.Provider>
{/snippet}

<Panel title={run ? "Run" : history ? "History" : "Unassigned Trades"}>
  {#snippet right()}
    {#if run}
      {#if run.open}
        <span class="text-primary">open · {holdScu} SCU · {money(holdCost)}</span>
      {:else}
        <span class="font-mono tabular-nums {tone(run.profit)}">Profit {money(run.profit)}</span>
      {/if}
    {:else}{trades.length} Trades{/if}
  {/snippet}
  {#if run}
    <div class="flex flex-wrap gap-x-6 gap-y-1 border-b px-4 py-2 font-mono text-xs">
      <span>Revenue {money(run.revenue) || "—"}</span>
      <span>Cost {money(run.cost) || "—"}</span>
      {#if run.writtenOff}<span class="text-destructive">
          Write-offs {money(run.writtenOff)}
        </span>{/if}
    </div>
  {/if}
  {#if run && !history && (chosen.length > 0 || shareableIds.length > 0)}
    <div class="flex flex-wrap items-center gap-2 border-b px-4 py-2 text-sm">
      {@render shareButton(
        "Share selected",
        "Adds the selected Trades to your UEX trade log. They aren't price reports.",
        () => share(chosen),
        "outline",
        chosen.length === 0,
      )}
      {@render shareButton(
        "Share all of this Run",
        "Adds this Run's Trades to your UEX trade log. They aren't price reports.",
        () => share(shareableIds),
        "outline",
      )}
    </div>
  {/if}
  {#if unassigned && trades.length > 0}
    <div class="flex flex-wrap items-center gap-2 border-b px-4 py-2 text-sm">
      <select
        aria-label="Ship"
        class="block h-8 min-w-0 rounded-md border border-input bg-background px-2 text-sm"
        value={targetShip}
        onchange={(e) => (assignShipId = Number(e.currentTarget.value))}
      >
        {#each ships as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
      </select>
      <Button
        type="button"
        size="sm"
        variant="outline"
        disabled={chosen.length === 0 || targetShip == null}
        onclick={() => act(() => commands.assignShip(chosen, targetShip!))}
      >
        Assign Ship
      </Button>
      <Button
        type="button"
        size="sm"
        variant="outline"
        disabled={chosen.length === 0}
        onclick={() => act(() => commands.keepAsHistory(chosen))}
      >
        Keep as history
      </Button>
    </div>
  {/if}
  {#if run && run.soldWithoutBuy > 0}
    <div class="flex items-center justify-between gap-3 border-b px-4 py-2 text-sm text-primary">
      <span>{run.soldWithoutBuy.toLocaleString()} SCU sold without a Buy</span>
      <Button type="button" size="sm" variant="outline" onclick={onaddbuy}>
        Add the missing Buy
      </Button>
    </div>
  {/if}
  {#if trades.length === 0}
    <p class="px-4 py-10 text-center text-muted-foreground">
      No Trades yet. Log your first Buy with the form.
    </p>
  {:else}
    <Table.Root>
      <Table.Header>
        <Table.Row class="hover:bg-transparent">
          {#if !history}<Table.Head class="h-9 w-8 pl-4"></Table.Head>{/if}
          <Table.Head class="h-9 {history ? 'pl-4' : ''} {MICRO}">Time</Table.Head>
          <Table.Head class="h-9 {MICRO}">Terminal</Table.Head>
          <Table.Head class="h-9 {MICRO}">Type</Table.Head>
          <Table.Head class="h-9 {MICRO}">Commodity</Table.Head>
          <Table.Head class="h-9 text-right {MICRO}">SCU</Table.Head>
          <Table.Head class="h-9 text-right {MICRO}">Price</Table.Head>
          <Table.Head class="h-9 text-right {MICRO}">Total</Table.Head>
          <Table.Head class="h-9 pr-4 {MICRO}"></Table.Head>
        </Table.Row>
      </Table.Header>
      <Table.Body>
        {#each trades as t, i (t.id)}
          {@const tag = shareTag(t)}
          <Table.Row
            class="cursor-pointer border-white/[0.06] hover:bg-white/[0.03] {editingId === t.id
              ? SELECTED
              : ''}"
            aria-selected={editingId === t.id}
            onclick={() => onload(t)}
          >
            {#if !history}
              <Table.Cell class="w-8 pl-4">
                {#if pickable(t)}
                  <input
                    type="checkbox"
                    aria-label="Select Trade"
                    checked={chosen.includes(t.id)}
                    onclick={(e) => e.stopPropagation()}
                    onchange={(e) =>
                      (picked = e.currentTarget.checked
                        ? [...chosen, t.id]
                        : chosen.filter((id) => id !== t.id))}
                  />
                {/if}
              </Table.Cell>
            {/if}
            <Table.Cell class="{history ? 'pl-4 ' : ''}font-mono text-xs whitespace-nowrap">
              {when(t.tradedAt)}
              {#if t.environment === "PTU"}<span class="text-primary">PTU</span>{/if}
            </Table.Cell>
            <Table.Cell class="whitespace-normal">{terminalName(t.terminalId ?? null)}</Table.Cell>
            <Table.Cell class="font-mono text-xs uppercase">
              {t.kind === "write_off" ? "Write-off" : t.kind}
            </Table.Cell>
            <Table.Cell>{commodityName(t.commodityId)}</Table.Cell>
            <Table.Cell class="text-right font-mono tabular-nums">
              {t.scu.toLocaleString()}
            </Table.Cell>
            <Table.Cell class="text-right font-mono tabular-nums">{money(t.price)}</Table.Cell>
            <Table.Cell class="text-right font-mono tabular-nums">
              {t.price == null ? "" : money(totalOf(t.scu, t.price))}
              {#if t.fee != null}
                <div class="text-[11px] text-muted-foreground">fee {money(t.fee)}</div>
              {/if}
            </Table.Cell>
            <Table.Cell class="pr-4 text-right whitespace-nowrap">
              {#if tag}
                <span
                  class="mr-2 font-mono text-[11px] {tag.failed
                    ? 'text-destructive'
                    : 'text-muted-foreground'}"
                  title={tag.title}
                >
                  {tag.text}
                </span>
              {/if}
              {#if !history}
                {#if t.share === "removed_on_uex"}
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onclick={(e) => {
                      e.stopPropagation();
                      void act(() => commands.deleteTrade(t.id));
                    }}
                  >
                    Delete here too
                  </Button>
                  {@render shareButton(
                    "Share again",
                    "Adds the Trade to your UEX trade log again. It isn't a price report.",
                    () => void share([t.id]),
                  )}
                {:else if isShareable(t)}
                  {@render shareButton(
                    t.share === "failed" ? "Retry" : "Share",
                    "Adds the Trade to your UEX trade log. It isn't a price report.",
                    () => void share([t.id]),
                  )}
                {/if}
              {/if}
              {#if run}
                {#if t.runMark}
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onclick={(e) => {
                      e.stopPropagation();
                      onmark(t.id, null);
                    }}
                  >
                    Undo {t.runMark === "split" ? "split" : "merge"}
                  </Button>
                {:else if i > 0}
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onclick={(e) => {
                      e.stopPropagation();
                      onmark(t.id, "split");
                    }}
                  >
                    Split here
                  </Button>
                {:else if canMerge}
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onclick={(e) => {
                      e.stopPropagation();
                      onmark(t.id, "merge");
                    }}
                  >
                    Merge with previous
                  </Button>
                {/if}
              {/if}
            </Table.Cell>
          </Table.Row>
        {/each}
      </Table.Body>
    </Table.Root>
  {/if}
</Panel>
