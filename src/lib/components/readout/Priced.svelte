<script lang="ts">
  import { age, shortAge } from "#lib/age.js";
  import { STALE_S } from "#lib/market.js";
  import { shortMoney } from "#lib/routes.js";
  import Tip from "./Tip.svelte";

  /** A price with its age right after it: ● and amber when under 6 h old, ○ when older. */
  let {
    value,
    at,
    now,
    scan = false,
    tips = true,
  }: {
    value: number | null;
    /** Unix seconds the price was reported or seen. */
    at: number;
    now: number;
    /** From the player's own Scan. */
    scan?: boolean;
    /** Off inside a button: a tooltip button can't nest in one. */
    tips?: boolean;
  } = $props();

  const fresh = $derived(now / 1000 - at <= STALE_S);
</script>

<span class="text-foreground">{shortMoney(value)}</span>
·
{#snippet seen()}
  {fresh ? "●" : "○"}
  {shortAge(at, now)}
{/snippet}

{#snippet source()}your Scan{/snippet}

{#if tips}
  <Tip
    class={fresh ? "font-medium text-primary" : ""}
    tip={`Price seen ${age(at, now)}. ● means under 6 h old, ○ older.${scan ? "" : " UEX prices are crowdsourced and can be stale."}`}
  >
    {@render seen()}
  </Tip>
  {#if scan}
    ·
    <Tip tip="You saw this price yourself, in a Scan or your own Trade, not UEX's Reported Price.">
      {@render source()}
    </Tip>
  {/if}
{:else}
  <span class={fresh ? "font-medium text-primary" : ""} title={age(at, now)}>
    {@render seen()}
  </span>
  {#if scan}· {@render source()}{/if}
{/if}
