<script lang="ts">
  import type { Snippet } from "svelte";
  import { Tooltip } from "bits-ui";
  import { cn } from "#lib/utils.js";

  /** Text that explains itself on hover and keyboard focus (the title attribute never shows on focus). */
  let {
    tip,
    class: cls = "",
    children,
  }: { tip: string; class?: string; children: Snippet } = $props();
</script>

<Tooltip.Provider delayDuration={200}>
  <Tooltip.Root>
    <Tooltip.Trigger
      type="button"
      class={cn(
        "cursor-help rounded-sm hover:underline hover:decoration-dotted focus-visible:ring-1 focus-visible:ring-ring focus-visible:outline-none",
        cls,
      )}
    >
      {@render children()}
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
