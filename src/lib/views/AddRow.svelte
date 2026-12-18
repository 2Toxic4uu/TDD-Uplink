<script lang="ts">
  import { commands, type Commodity_Serialize as Commodity } from "#lib/bindings.js";
  import SearchSelect from "#lib/components/SearchSelect.svelte";
  import { Button } from "#lib/components/ui/button/index.js";
  import { LEVELS, int } from "./VisitTable.svelte";

  /** A row the OCR missed, added by hand to the Scan whose screenshot is shown (#12). */
  let {
    scanId,
    scanNumber,
    commodities,
    onadded,
  }: {
    scanId: number;
    scanNumber: number | undefined;
    commodities: Commodity[];
    /** Called after the row was saved, with the Scan's id. */
    onadded: (scanId: number) => void;
  } = $props();

  // Same look as the Input component; there's no house select yet.
  const select =
    "h-8 rounded-md border border-input bg-background px-2 text-sm aria-invalid:border-destructive";
  const number = `${select} w-24 text-right font-mono`;

  const empty = () => ({
    commodityId: null as number | null,
    level: null as number | null,
    scu: null as number | null,
    price: null as number | null,
  });
  let adding = $state(false);
  let draft = $state(empty());
  let error = $state("");

  // Another screenshot gets a fresh form.
  $effect(() => {
    void scanId;
    adding = false;
    draft = empty();
    error = "";
  });

  async function addRow() {
    error = "";
    try {
      await commands.addObservation(scanId, draft);
      adding = false;
      draft = empty();
    } catch (e) {
      error = String(e);
    }
    onadded(scanId);
  }
</script>

{#if adding}
  <div class="basis-full space-y-2 rounded-md border p-3">
    <p class="text-sm font-medium">Add a row screenshot #{scanNumber} missed</p>
    <SearchSelect
      class="w-full"
      ariaLabel="Commodity"
      items={commodities.map((c) => ({ id: c.id, label: c.name, hint: c.code }))}
      value={draft.commodityId}
      allowEmpty
      placeholder="Pick…"
      onpick={(id) => (draft.commodityId = id)}
    />
    <div class="flex gap-2">
      <select
        class="{select} min-w-0 flex-1"
        aria-label="Level"
        value={draft.level ?? ""}
        onchange={(e) => (draft.level = int(e.currentTarget.value))}
      >
        <option value="">?</option>
        {#each LEVELS as name, i (name)}
          <option value={i + 1}>{name}</option>
        {/each}
      </select>
      <input
        class={number}
        aria-label="SCU"
        placeholder="SCU"
        inputmode="numeric"
        value={draft.scu ?? ""}
        onchange={(e) => (draft.scu = int(e.currentTarget.value))}
      />
      <input
        class={number}
        aria-label="Price per SCU"
        placeholder="Price"
        inputmode="numeric"
        value={draft.price ?? ""}
        onchange={(e) => (draft.price = int(e.currentTarget.value))}
      />
    </div>
    <div class="flex gap-2">
      <Button size="sm" disabled={draft.commodityId == null || !draft.price} onclick={addRow}>
        Add
      </Button>
      <Button
        size="sm"
        variant="ghost"
        onclick={() => {
          adding = false;
          draft = empty();
          error = "";
        }}
      >
        Cancel
      </Button>
    </div>
    {#if error}<p class="text-sm text-destructive">{error}</p>{/if}
  </div>
{:else}
  <Button size="sm" variant="outline" onclick={() => (adding = true)}>Add a missed row</Button>
{/if}
