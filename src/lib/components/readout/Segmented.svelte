<script lang="ts" generics="T extends string">
  import { mergeProps, Tooltip } from "bits-ui";
  import { Button } from "#lib/components/ui/button/index.js";

  /** A framed group of buttons where one is on; the active one is amber. */
  let {
    options,
    value = $bindable(),
    label,
    onchange,
  }: {
    /** `hint`: a tooltip for that button, shown on hover and on keyboard focus. */
    options: readonly { value: T; label: string; hint?: string }[];
    value: T;
    /** For screen readers: what the group picks. */
    label: string;
    onchange?: (value: T) => void;
  } = $props();
</script>

<div class="inline-flex gap-0.5 rounded-md border p-0.5" role="group" aria-label={label}>
  {#each options as o (o.value)}
    {#snippet optionButton(triggerProps: Record<string, unknown>)}
      <Button
        size="sm"
        variant={value === o.value ? "secondary" : "ghost"}
        class={value === o.value ? "text-primary" : ""}
        aria-pressed={value === o.value}
        {...mergeProps(triggerProps, { onclick: () => ((value = o.value), onchange?.(o.value)) })}
      >
        {o.label}
      </Button>
    {/snippet}
    {#if o.hint}
      <!-- Not the title attribute: that never shows on keyboard focus. -->
      <Tooltip.Provider delayDuration={200}>
        <Tooltip.Root>
          <Tooltip.Trigger>
            {#snippet child({ props })}{@render optionButton(props)}{/snippet}
          </Tooltip.Trigger>
          <Tooltip.Portal>
            <Tooltip.Content
              sideOffset={4}
              class="z-50 max-w-64 rounded-md border bg-popover px-2 py-1 font-sans text-xs text-popover-foreground shadow-md"
            >
              {o.hint}
            </Tooltip.Content>
          </Tooltip.Portal>
        </Tooltip.Root>
      </Tooltip.Provider>
    {:else}
      {@render optionButton({})}
    {/if}
  {/each}
</div>
