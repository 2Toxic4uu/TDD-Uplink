<script lang="ts">
  import type { Run_Serialize as Run, Session_Serialize as Session } from "#lib/bindings.js";
  import { MICRO, Panel, SELECTED, Segmented } from "#lib/components/readout/index.js";
  import { runKey } from "#lib/ledger.js";

  const ENVS = [
    { value: "LIVE", label: "LIVE" },
    { value: "PTU", label: "PTU" },
  ];

  let {
    sessions,
    unassigned,
    history = 0,
    selected,
    environment = $bindable("LIVE"),
    shipName,
    commodities,
    money,
    when,
    onselect,
  }: {
    sessions: Session[];
    unassigned: number;
    /** Trades kept as history. */
    history?: number;
    /** A Run's first Trade id, "unassigned" or "history". */
    selected: number | "unassigned" | "history" | null;
    environment?: string;
    shipName: (id: number) => string;
    /** The commodity names a Run traded, comma-separated. */
    commodities: (r: Run) => string;
    money: (v: number | null | undefined) => string;
    when: (at: number) => string;
    onselect: (key: number | "unassigned" | "history" | null) => void;
  } = $props();

  const day = (at: number) =>
    new Date(at * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });
  const clock = (at: number) =>
    new Date(at * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const tone = (v: number | null) => (v == null ? "" : v < 0 ? "text-destructive" : "text-readout");
  const item = "block w-full border-b px-4 py-2 text-left text-sm hover:bg-white/[0.03]";
</script>

<Panel title="Sessions" class="self-start">
  {#snippet right()}
    <Segmented options={ENVS} bind:value={environment} label="Environment" />
  {/snippet}
  <nav aria-label="Sessions">
    {#if unassigned > 0}
      <button
        type="button"
        class="{item} {selected === 'unassigned' ? SELECTED : ''}"
        onclick={() => onselect("unassigned")}
      >
        <div class="font-medium">Unassigned</div>
        <div class={MICRO}>{unassigned} Trades without a Ship</div>
      </button>
    {/if}
    {#if history > 0}
      <button
        type="button"
        class="{item} {selected === 'history' ? SELECTED : ''}"
        onclick={() => onselect("history")}
      >
        <div class="font-medium">History</div>
        <div class={MICRO}>{history} Trades kept as history</div>
      </button>
    {/if}
    {#each sessions as s (s.startedAt)}
      <div class="border-b last:border-b-0">
        <div class="flex items-center justify-between gap-2 px-4 pt-2 text-sm font-medium">
          <span>{day(s.startedAt)} · {clock(s.startedAt)}–{clock(s.endedAt)}</span>
          <span class="font-mono tabular-nums {tone(s.profit)}">{money(s.profit)}</span>
        </div>
        {#each s.runs as r (runKey(r))}
          <button
            type="button"
            class="{item} border-b-0 {selected === runKey(r) ? SELECTED : ''}"
            title={when(r.startedAt)}
            onclick={() => onselect(runKey(r))}
          >
            <div class="flex items-center justify-between gap-2">
              <span>{shipName(r.shipId)}</span>
              {#if r.open}
                <span class="font-mono text-xs text-primary">open</span>
              {:else}
                <span class="font-mono text-xs tabular-nums {tone(r.profit)}">
                  {money(r.profit)}
                </span>
              {/if}
            </div>
            <div class="flex items-center justify-between gap-2 {MICRO}">
              <span class="truncate">
                {commodities(r)}
              </span>
              {#if r.open}
                <span class="shrink-0">
                  {r.hold.reduce((a, h) => a + h.scu, 0)} SCU · {money(
                    r.hold.reduce((a, h) => a + (h.cost ?? 0), 0),
                  )}
                </span>
              {/if}
            </div>
          </button>
        {/each}
      </div>
    {/each}
  </nav>
</Panel>
