<script lang="ts">
  import { untrack } from "svelte";
  import {
    commands,
    type Ship_Serialize as Ship,
    type Vehicle_Serialize as Vehicle,
  } from "#lib/bindings.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import { Input } from "#lib/components/ui/input/index.js";
  import { Label } from "#lib/components/ui/label/index.js";
  import { MICRO } from "#lib/components/readout/index.js";

  let {
    ship,
    vehicles,
    onsaved,
    oncancel,
  }: {
    /** Leave out to add a new Ship. */
    ship?: Ship;
    vehicles: Vehicle[];
    onsaved: (id: number) => void;
    oncancel: () => void;
  } = $props();

  // The form edits a copy: the Ship it came from is read once, on open.
  const start = untrack(() => ship);
  let name = $state(start?.name ?? "");
  let model = $state(start?.modelName ?? "");
  /** A number input binds a number; empty is null or undefined. */
  let capacity = $state<number | null | undefined>(start?.capacityOverride ?? null);
  let error = $state("");
  let saving = $state(false);

  const vehicle = $derived(vehicles.find((v) => v.name === model.trim()));
  const needsCapacity = $derived(!vehicle?.scu);
  const uid = $props.id();

  async function save(e: SubmitEvent) {
    e.preventDefault();
    error = "";
    if (model.trim() && !vehicle) {
      error = "Pick a model from the list, or leave it empty.";
      return;
    }
    const cap = capacity ?? null;
    if (cap != null && !(Number.isInteger(cap) && cap >= 1 && cap <= 100000)) {
      error = "Capacity must be a whole number from 1 to 100000 SCU.";
      return;
    }
    if (cap == null && needsCapacity) {
      error = vehicle
        ? "UEX doesn't know this model's capacity: enter it."
        : "Enter the capacity, or pick a model.";
      return;
    }
    saving = true;
    try {
      const n = name.trim() || vehicle?.name || "";
      const id = vehicle?.id ?? null;
      if (ship) {
        await commands.editShip(ship.id, n, id, cap);
        onsaved(ship.id);
      } else {
        onsaved(await commands.addShip(n, id, cap));
      }
    } catch (err) {
      error = String(err);
    } finally {
      saving = false;
    }
  }
</script>

<form class="space-y-3 rounded-md border p-3" onsubmit={save}>
  <div class="grid gap-3 sm:grid-cols-2">
    <div class="space-y-1.5">
      <Label for="{uid}-model" class={MICRO}>Model</Label>
      <Input id="{uid}-model" list="{uid}-models" placeholder="Search models" bind:value={model} />
      <datalist id="{uid}-models">
        {#each vehicles as v (v.id)}<option value={v.name}></option>{/each}
      </datalist>
    </div>
    <div class="space-y-1.5">
      <Label for="{uid}-name" class={MICRO}>Name</Label>
      <Input id="{uid}-name" placeholder={vehicle?.name ?? "My Ship"} bind:value={name} />
    </div>
  </div>
  <div class="space-y-1.5">
    <Label for="{uid}-cap" class={MICRO}>Cargo capacity (SCU)</Label>
    <Input
      id="{uid}-cap"
      type="number"
      min="1"
      max="100000"
      class="w-40"
      placeholder={vehicle?.scu ? `${vehicle.scu} (model)` : vehicle ? "Needed" : "Enter SCU"}
      bind:value={capacity}
    />
    <p class="text-xs text-muted-foreground">
      {!vehicle
        ? "Pick a model, or enter your Ship's cargo capacity."
        : vehicle.scu
          ? "Leave empty to use the model's capacity."
          : "UEX has no capacity for this model, so Routes need yours."}
    </p>
  </div>
  <div class="flex items-center gap-2">
    <Button type="submit" size="sm" disabled={saving}>{ship ? "Save" : "Add Ship"}</Button>
    <Button type="button" size="sm" variant="ghost" onclick={oncancel}>Cancel</Button>
    {#if error}<span class="text-sm text-destructive">{error}</span>{/if}
  </div>
</form>
