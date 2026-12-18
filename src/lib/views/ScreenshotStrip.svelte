<script lang="ts">
  import type {
    ScanSummary_Serialize as ScanSummary,
    Terminal_Serialize as Terminal,
  } from "#lib/bindings.js";
  import { age } from "#lib/age.js";
  import { needsAttention, sendable } from "#lib/scan-groups.js";
  import { RISK_TAG } from "#lib/components/readout/index.js";
  import { Badge } from "#lib/components/ui/badge/index.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import SearchSelect from "#lib/components/SearchSelect.svelte";

  let {
    scans,
    numbers,
    images,
    terminals,
    dups,
    selectedId,
    isPicked,
    onselect,
    oncheck,
    onedit,
    ondiscard,
  }: {
    /** The Visit's Scans, oldest first. */
    scans: ScanSummary[];
    numbers: Record<number, number>;
    /** Panel pictures (data URLs) by Scan id; missing while loading. */
    images: Record<number, string>;
    terminals: Terminal[];
    /** Duplicate rows by Scan id. */
    dups: Record<number, number>;
    selectedId: number | null;
    isPicked: (s: ScanSummary) => boolean;
    onselect: (id: number) => void;
    oncheck: (id: number, on: boolean) => void;
    onedit: (id: number, terminalId: number | null, tab: string | null) => void;
    ondiscard: (id: number) => void;
  } = $props();

  // Same look as the Input component; there's no house select yet.
  const select =
    "h-8 rounded-md border border-input bg-background px-2 text-sm aria-invalid:border-destructive";

  const locked = (s: ScanSummary) => s.sendState === "queued" || s.sendState === "sent";

  /** What the player has to fix on this screenshot, if anything. */
  function problem(s: ScanSummary): string | null {
    if (locked(s)) return null;
    if (s.terminalGuessed) return "Terminal taken from the previous screenshot.";
    if (s.inventoryIsShip) return `Ship in the inventory box (${s.inventory}); pick the Terminal.`;
    if (s.terminalId == null)
      return s.inventory
        ? `"${s.inventory}" matches no Terminal.`
        : "Station name unreadable; pick the Terminal.";
    if (s.tab == null) return "Tab unknown; pick it.";
    return null;
  }

  let strip = $state<HTMLUListElement>();

  // Any way of picking a screenshot (Needs attention, a table row, a card) brings its card into
  // view. Only scrollLeft moves, so the page and the aside never scroll vertically; a card that
  // is already visible stays put.
  $effect(() => {
    const card = strip?.querySelector<HTMLElement>(`[data-scan="${selectedId}"]`);
    if (!strip || !card) return;
    const left = card.offsetLeft; // the strip is `relative`, so it is the offsetParent
    const right = left + card.offsetWidth;
    if (left < strip.scrollLeft) strip.scrollLeft = left;
    else if (right > strip.scrollLeft + strip.clientWidth)
      strip.scrollLeft = right - strip.clientWidth;
  });

  const terminalItems = $derived(
    terminals.map((t) => ({ id: t.id, label: t.fullName, hint: t.location })),
  );
</script>

<ul bind:this={strip} class="relative flex gap-2 overflow-x-auto pb-1" aria-label="Screenshots">
  {#each scans as s (s.id)}
    {@const msg = problem(s)}
    {@const failed = s.sendState === "failed" ? (s.sendError ?? "Sending failed.") : null}
    <li
      data-scan={s.id}
      class="w-64 shrink-0 space-y-1 rounded-md border p-2 text-sm {s.id === selectedId
        ? 'border-primary'
        : ''}"
    >
      <div class="flex items-center gap-2">
        <input
          type="checkbox"
          class="size-4 accent-primary"
          aria-label="Send screenshot #{numbers[s.id]}"
          disabled={!sendable(s)}
          checked={isPicked(s)}
          onchange={(e) => oncheck(s.id, e.currentTarget.checked)}
        />
        <button
          type="button"
          class="font-medium hover:underline"
          aria-pressed={s.id === selectedId}
          onclick={() => onselect(s.id)}
        >
          #{numbers[s.id]}
        </button>
        <span class="text-xs text-muted-foreground tabular-nums">{age(s.takenAt)}</span>
        {#if s.environment === "PTU"}<Badge variant="secondary">PTU</Badge>{/if}
        {#if s.sendState === "sent"}<Badge variant="outline">Sent</Badge>
        {:else if s.sendState === "queued"}<Badge variant="secondary">Waiting to send</Badge>
        {:else if s.sendState === "failed"}<Badge variant="destructive" title={s.sendError ?? ""}>
            Not sent
          </Badge>
        {:else if needsAttention(s)}<Badge variant="secondary">Check</Badge>{/if}
        {#if s.sendState !== "queued"}
          <Button
            size="sm"
            variant="ghost"
            class="ml-auto h-6 px-2"
            onclick={() => ondiscard(s.id)}
          >
            Discard
          </Button>
        {/if}
      </div>
      <button type="button" class="relative block w-full" onclick={() => onselect(s.id)}>
        {#if dups[s.id]}
          <Badge variant="destructive" class="{RISK_TAG} absolute top-1 right-1">
            {dups[s.id]} dup
          </Badge>
        {/if}
        {#if images[s.id]}
          <img
            src={images[s.id]}
            alt="Panel of screenshot #{numbers[s.id]}"
            class="h-36 w-full rounded object-cover object-top"
          />
        {:else}
          <span class="text-xs text-muted-foreground">Loading…</span>
        {/if}
      </button>
      <select
        class="{select} w-full"
        aria-label="Tab of screenshot #{numbers[s.id]}"
        disabled={locked(s)}
        aria-invalid={s.tab == null}
        value={s.tab ?? ""}
        onchange={(e) => onedit(s.id, s.terminalId, e.currentTarget.value || null)}
      >
        <option value="">Pick the tab…</option>
        <option value="buy">Buy</option>
        <option value="sell">Local Market Value</option>
      </select>
      <SearchSelect
        class="w-full"
        ariaLabel="Other Terminal for screenshot #{numbers[s.id]}"
        items={terminalItems}
        disabled={locked(s)}
        ariaInvalid={s.terminalId == null}
        value={s.terminalId}
        allowEmpty
        placeholder="Other Terminal…"
        onpick={(id) => onedit(s.id, id, s.tab)}
      />
      {#if failed}<p class="text-xs text-destructive">{failed}</p>{/if}
      {#if msg}<p class="text-xs text-muted-foreground">{msg}</p>{/if}
    </li>
  {/each}
</ul>
