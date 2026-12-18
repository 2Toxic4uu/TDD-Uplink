<script lang="ts">
  import type { Problem, ProblemFix, ProblemLine } from "#lib/scan-groups.js";
  import { Button } from "#lib/components/ui/button/index.js";
  import { Panel } from "#lib/components/readout/index.js";

  let {
    lines,
    onjump,
    onfix,
  }: {
    lines: ProblemLine[];
    /** Select the problem's first row and its screenshot. */
    onjump: (p: Problem) => void;
    onfix: (p: Problem) => void;
  } = $props();

  const LABELS: Record<ProblemFix, string> = {
    "open-settings": "Open Settings",
    "confirm-terminal": "Confirm Terminal",
    "discard-scan": "Discard screenshot",
    "delete-duplicates": "Delete all duplicates",
    retry: "Retry",
  };
</script>

{#if lines.length > 0}
  <!-- Capped on wide windows so a long list never squeezes the Visit table away. -->
  <Panel title="Needs attention" class="xl:max-h-48 xl:shrink-0 xl:overflow-y-auto">
    {#snippet right()}{lines.length}{/snippet}
    <ul>
      {#each lines as p (p.id)}
        <li class="flex items-center gap-3 border-b px-4 py-2 text-sm last:border-b-0">
          <span
            class="size-2 shrink-0 rounded-full {p.red ? 'bg-destructive' : 'bg-primary'}"
            aria-hidden="true"
          ></span>
          <span class="min-w-0 flex-1 {p.red ? 'text-destructive' : ''}">
            {#if p.items[0]?.number == null}
              <button
                type="button"
                class="text-left hover:underline"
                onclick={() => onjump(p.items[0].problem)}
              >
                {p.text}
              </button>
            {:else}
              {p.text}
              {#each p.items as item, i (item.problem.id)}
                <button type="button" class="hover:underline" onclick={() => onjump(item.problem)}>
                  #{item.number}
                </button>{i < p.items.length - 1 ? ", " : ""}
              {/each}
            {/if}
          </span>
          {#if p.fix}
            <Button
              size="sm"
              variant="outline"
              onclick={() => p.items.forEach((i) => onfix(i.problem))}
            >
              {p.fix === "discard-scan" && p.items.length > 1
                ? "Discard screenshots"
                : LABELS[p.fix]}
            </Button>
          {/if}
        </li>
      {/each}
    </ul>
  </Panel>
{/if}
