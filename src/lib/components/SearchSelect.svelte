<script lang="ts">
  import { searchItems, type PickItem } from "#lib/search.js";

  let {
    items,
    value,
    onpick,
    placeholder = "",
    ariaLabel,
    ariaInvalid,
    disabled = false,
    allowEmpty = false,
    class: className = "",
  }: {
    items: PickItem[];
    value: number | null;
    onpick: (id: number | null) => void;
    /** Shown when nothing is picked; also the label of the empty choice. */
    placeholder?: string;
    ariaLabel: string;
    ariaInvalid?: boolean;
    disabled?: boolean;
    /** Offer an empty choice (placeholder) at the top of the list. */
    allowEmpty?: boolean;
    class?: string;
  } = $props();

  // Same look as the Input component; there's no house select yet.
  const field =
    "h-8 rounded-md border border-input bg-background px-2 text-sm aria-invalid:border-destructive";
  const uid = $props.id();
  const listId = `ss-list-${uid}`;

  let open = $state(false);
  let query = $state("");
  let active = $state(0);
  let input: HTMLInputElement;
  // Fixed position, so a scrolling parent (the screenshot strip, the Visit table) can't clip the list.
  let place = $state("");

  const current = $derived(items.find((i) => i.id === value)?.label ?? "");
  const shown = $derived(searchItems(items, query));
  // Entries: the optional empty choice, then the matches.
  const options = $derived<{ id: number | null; label: string; hint?: string }[]>([
    ...(allowEmpty && !query.trim() ? [{ id: null, label: placeholder }] : []),
    ...shown,
  ]);

  function show() {
    if (open || disabled) return;
    query = "";
    active = Math.max(
      0,
      options.findIndex((o) => o.id === value),
    );
    const r = input.getBoundingClientRect();
    // Open upwards when there's no room for the list (max-h-72 = 288px) below.
    const vertical =
      innerHeight - r.bottom < 292 && r.top > innerHeight - r.bottom
        ? `bottom: ${innerHeight - r.top + 4}px`
        : `top: ${r.bottom + 4}px`;
    // The list may be wider than its field (max 28rem = 448px): near the right edge,
    // grow it leftwards instead, and never past the window.
    const vw = document.documentElement.clientWidth;
    const flip = vw - r.left < 456 && r.right > vw - r.left;
    const horizontal = flip ? `right: ${vw - r.right}px` : `left: ${r.left}px`;
    const room = (flip ? r.right : vw - r.left) - 8;
    place = `${vertical}; ${horizontal}; min-width: max(${r.width}px, 12rem); max-width: min(28rem, ${room}px)`;
    open = true;
  }
  function close() {
    open = false;
    query = "";
  }
  function pick(id: number | null) {
    close();
    if (id !== value) onpick(id);
  }
  function keydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!open) return show();
      const n = options.length;
      if (n) active = (active + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
      document.getElementById(`${listId}-${active}`)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter" && open) {
      e.preventDefault();
      if (options[active]) pick(options[active].id);
    } else if (e.key === "Escape" && open) {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Tab") close();
  }
</script>

<svelte:window
  onscrollcapture={(e) => {
    // The fixed list would drift away from its field; scrolling the list itself is fine.
    if (open && !(e.target instanceof Node && document.getElementById(listId)?.contains(e.target)))
      input.blur();
  }}
  onresize={() => open && input.blur()}
/>

<div class="relative {className}">
  <input
    bind:this={input}
    type="text"
    role="combobox"
    autocomplete="off"
    class="{field} w-full"
    aria-label={ariaLabel}
    aria-invalid={ariaInvalid}
    aria-expanded={open}
    aria-controls={listId}
    aria-autocomplete="list"
    aria-activedescendant={open && options.length ? `${listId}-${active}` : undefined}
    {disabled}
    placeholder={open ? current || placeholder : placeholder}
    value={open ? query : current}
    onfocus={show}
    onclick={show}
    oninput={(e) => {
      open = true;
      query = e.currentTarget.value;
      active = 0;
    }}
    onkeydown={keydown}
    onblur={close}
  />
  {#if open}
    <ul
      id={listId}
      role="listbox"
      aria-label={ariaLabel}
      style={place}
      class="fixed z-50 max-h-72 w-max overflow-y-auto rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md"
    >
      {#each options as o, i (o.id ?? "none")}
        <!-- mousedown + preventDefault keeps focus in the input, so blur doesn't close first. -->
        <li
          id="{listId}-{i}"
          role="option"
          aria-selected={o.id === value}
          class="flex cursor-pointer flex-wrap items-baseline justify-between gap-x-3 rounded-sm px-2 py-1 {i ===
          active
            ? 'bg-accent text-accent-foreground'
            : ''}"
          onmousedown={(e) => {
            e.preventDefault();
            pick(o.id);
          }}
          onmousemove={() => (active = i)}
        >
          <span>{o.label}</span>
          {#if o.hint}<span
              class="max-w-full min-w-0 truncate text-xs text-muted-foreground"
              title={o.hint}
            >
              {o.hint}
            </span>{/if}
        </li>
      {:else}
        <li class="px-2 py-1 text-muted-foreground">No match</li>
      {/each}
    </ul>
  {/if}
</div>
