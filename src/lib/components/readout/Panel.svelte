<script lang="ts">
  import type { Snippet } from "svelte";
  import { cn } from "#lib/utils.js";
  import { MICRO } from "./styles.js";

  /** The app's framed panel: a mono uppercase title strip, the content, an optional footer. */
  let {
    title,
    right,
    footer,
    class: className = "",
    children,
  }: {
    title: string;
    /** Right side of the title strip: text, a count, a status. */
    right?: Snippet;
    /** A mono footnote line under the content. */
    footer?: Snippet;
    class?: string;
    children: Snippet;
  } = $props();
</script>

<!-- overflow-clip, not -hidden: hidden makes Panel a scroll container, so a sticky header inside sticks to the Panel instead of the page (#93). -->
<section class={cn("min-w-0 overflow-clip rounded-md border bg-card/40", className)}>
  <div class="flex items-center justify-between gap-3 border-b px-4 py-2 {MICRO} text-[11px]">
    <h2 class="font-normal">{title}</h2>
    {#if right}<span>{@render right()}</span>{/if}
  </div>
  {@render children()}
  {#if footer}
    <p class="border-t px-4 py-2 font-mono text-[11px] text-muted-foreground">
      {@render footer()}
    </p>
  {/if}
</section>
