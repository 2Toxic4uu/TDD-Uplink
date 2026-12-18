<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { listen } from "@tauri-apps/api/event";
  import { Tooltip } from "bits-ui";
  import {
    commands,
    type Commodity_Serialize as Commodity,
    type ObservationRow_Serialize as ObservationRow,
    type ScanSummary_Serialize as ScanSummary,
    type Terminal_Serialize as Terminal,
  } from "#lib/bindings.js";
  import { age } from "#lib/age.js";
  import { addSent, app } from "#lib/app.svelte.js";
  import { sendProgress } from "#lib/sendProgress.js";
  import {
    groupScans,
    needsAttention,
    screenshotNumbers,
    sendable,
    visitProblems,
    groupProblems,
    visitRows,
    visitState,
    type Problem,
    type VisitRow,
  } from "#lib/scan-groups.js";
  import { Button, buttonVariants } from "#lib/components/ui/button/index.js";
  import SearchSelect from "#lib/components/SearchSelect.svelte";
  import { MICRO, Panel, SELECTED } from "#lib/components/readout/index.js";
  import NeedsAttention from "#lib/views/NeedsAttention.svelte";
  import ScreenshotStrip from "#lib/views/ScreenshotStrip.svelte";
  import { readSession, writeSession } from "#lib/session.js";
  import VisitTable from "#lib/views/VisitTable.svelte";
  import AddRow from "#lib/views/AddRow.svelte";

  let scans = $state<ScanSummary[]>([]);
  let terminals = $state<Terminal[]>([]);
  let commodities = $state<Commodity[]>([]);
  let error = $state("");
  /**
   * Ids of the selected Visit's Scans (ids are stable, Visit indexes aren't). All of
   * them, so discarding the newest one keeps the player in the same Visit.
   */
  // Remembered per session; a stale id matches no group and falls back to the first.
  let selected = $state<number[]>(
    readSession("visit", (v): v is number[] => Array.isArray(v) && v.every(Number.isInteger), []),
  );
  $effect(() => writeSession("visit", selected));

  const groups = $derived(groupScans(scans));
  const group = $derived(
    groups.find((g) => g.some((s) => selected.includes(s.id))) ?? groups[0] ?? [],
  );
  const numbers = $derived(screenshotNumbers(group));
  const ordered = $derived([...group].sort((a, b) => (numbers[a.id] ?? 0) - (numbers[b.id] ?? 0)));

  /** Rows and panel pictures by Scan id. Pictures are cut once per id: list reloads hand
   * new ScanSummary objects and must not re-fetch (re-cutting every picture is slow). */
  let rowsByScan = $state<Record<number, ObservationRow[]>>({});
  let images = $state<Record<number, string>>({});
  const requested = new SvelteSet<number>();
  const requestedRows = new SvelteSet<number>();

  async function loadRows(id: number) {
    try {
      rowsByScan[id] = await commands.scanObservations(id);
    } catch (e) {
      requestedRows.delete(id); // try again next time the Visit shows
      editError = String(e);
    }
  }

  $effect(() => {
    const ids = group.map((s) => s.id);
    // untrack: the request sets are bookkeeping, not inputs.
    untrack(() => load(ids));
  });

  function load(ids: number[]) {
    for (const id of ids) {
      if (!requestedRows.has(id)) {
        requestedRows.add(id);
        void loadRows(id);
      }
      if (!requested.has(id)) {
        requested.add(id);
        commands.scanImage(id, false).then(
          (src) => (images[id] = src),
          (e: unknown) => {
            requested.delete(id);
            editError = String(e);
          },
        );
      }
    }
  }

  /** The player's checkbox choices; without one, ready Scans are checked and others not. */
  let picked = $state<Record<number, boolean>>({});
  const isPicked = (s: ScanSummary) => sendable(s) && (picked[s.id] ?? !needsAttention(s));
  const rows = $derived(visitRows(group, rowsByScan));
  let selectedScanId = $state<number | null>(null);
  /** By screenshot and position, not by key: picking a commodity changes the row's key. */
  let selectedAt = $state<{ scanId: number; position: number } | null>(null);
  const selectedRow = $derived(
    rows.find((r) => r.scanId === selectedAt?.scanId && r.row.position === selectedAt.position) ??
      null,
  );
  const selectedKey = $derived(selectedRow?.key ?? null);
  /** The picture shown: the clicked screenshot, else the newest one. */
  const pictureId = $derived(
    group.find((s) => s.id === selectedScanId)?.id ?? selectedRow?.scanId ?? group[0]?.id,
  );
  /**
   * The picture on screen: follows `pictureId` only once its image is loaded. A new newest
   * screenshot has no image for a moment; switching at once emptied the aside, its scroll
   * clamped to 0 and the player lost their place on the picture.
   */
  let shownId = $state<number | undefined>();
  $effect(() => {
    if (pictureId != null && images[pictureId]) shownId = pictureId;
    else if (shownId != null && !group.some((s) => s.id === shownId)) shownId = undefined;
  });
  /** The panel picture at full panel width instead of a small preview. */
  let big = $state(false);
  /** Whole screenshots (the ones sent to UEX), read only when the big view opens. */
  let fullImages = $state<Record<number, string>>({});
  const requestedFull = new SvelteSet<number>();

  $effect(() => {
    const id = pictureId;
    if (!big || id == null) return;
    untrack(() => {
      if (requestedFull.has(id)) return;
      requestedFull.add(id);
      commands.scanImage(id, true).then(
        (src) => (fullImages[id] = src),
        (e: unknown) => {
          requestedFull.delete(id);
          editError = String(e);
        },
      );
    });
  });

  function selectRow(r: VisitRow) {
    selectedAt = { scanId: r.scanId, position: r.row.position };
    selectedScanId = r.scanId;
  }

  let editError = $state("");
  /** A change can make rows of any Scan of the Visit a duplicate, so reload them all. */
  async function reloadRows() {
    await Promise.all(group.map((s) => loadRows(s.id)));
  }
  async function afterRowEdit() {
    await loadScans();
    // A Terminal change can move a screenshot into or out of another Visit, whose duplicates
    // change too: drop every other Visit's cached rows so they reload when it is opened.
    const keep = new Set(group.map((s) => s.id));
    for (const id of Object.keys(rowsByScan).map(Number))
      if (!keep.has(id)) {
        delete rowsByScan[id];
        requestedRows.delete(id);
      }
    await reloadRows();
  }

  async function deleteRow(scanId: number, position: number) {
    editError = "";
    try {
      await commands.deleteObservation(scanId, position);
    } catch (e) {
      editError = String(e);
    }
    await afterRowEdit();
  }

  async function editScan(id: number, terminalId: number | null, tab: string | null) {
    editError = "";
    try {
      await commands.editScan(id, terminalId, tab);
    } catch (e) {
      editError = String(e);
    }
    await afterRowEdit();
  }

  const isLocked = (s: ScanSummary) => s.sendState === "queued" || s.sendState === "sent";
  /** Every Scan of the Visit is queued or sent: nothing left to edit. */
  const allLocked = $derived(group.every(isLocked));
  /** The Terminal all unlocked Scans of the Visit share, if they do. */
  const visitTerminal = $derived.by(() => {
    if (allLocked) return group[0]?.terminalId ?? null;
    const ids = new Set(group.filter((s) => !isLocked(s)).map((s) => s.terminalId));
    return ids.size === 1 ? ([...ids][0] ?? null) : null;
  });

  async function setVisitTerminal(terminalId: number | null) {
    editError = "";
    try {
      for (const s of group.filter((x) => !isLocked(x)))
        await commands.editScan(s.id, terminalId, s.tab);
    } catch (e) {
      editError = String(e);
    }
    await afterRowEdit();
  }

  async function discardOne(id: number) {
    editError = "";
    try {
      await commands.discardScan(id);
    } catch (e) {
      editError = String(e);
    }
    await loadScans();
    await reloadRows();
  }

  const toSend = $derived(group.filter(isPicked));
  const pictureScan = $derived(group.find((s) => s.id === shownId));
  const problems = $derived(visitProblems(group, rowsByScan, app.status?.hasSecretKey ?? true));
  const problemLines = $derived(groupProblems(group, problems));
  /** Duplicate rows per Scan, for the thumbnails' "N DUP" tag. */
  const dups = $derived(
    Object.fromEntries(
      group.map((s) => [s.id, (rowsByScan[s.id] ?? []).filter((r) => r.duplicate).length]),
    ),
  );
  const sending = $state({ error: "" });
  /** This Visit's share of the last send; the bar shows while any of it is queued. */
  const progress = $derived(sendProgress(app.sentIds, group));

  /** Sends the ticked screenshots, or just `ids` (Retry from Needs attention). */
  async function send(ids = toSend.map((s) => s.id)) {
    sending.error = "";
    try {
      if ((await commands.sendScans(ids)) === 0)
        sending.error = "Nothing could be sent: check the screenshot's Terminal and tab.";
      else await addSent(ids);
    } catch (e) {
      sending.error = String(e);
    }
    await loadScans();
  }

  /** Queued Scans stay: the Submitter may be sending them right now. */
  const discardable = $derived(group.filter((s) => s.sendState !== "queued"));
  /** Visit (by its first Scan's id) whose Discard asks "Yes / No". */
  let confirming = $state<number | null>(null);
  let discardError = $state("");

  async function discardVisit() {
    discardError = "";
    try {
      for (const s of discardable) await commands.discardScan(s.id);
    } catch (e) {
      discardError = String(e);
    }
    confirming = null;
    await loadScans();
  }

  /** Scans whose Terminal was taken from the Scan before; one click confirms them all. */
  const guessed = $derived(group.filter((s) => s.terminalGuessed));
  let confirmError = $state("");

  async function confirmTerminal() {
    confirmError = "";
    try {
      await commands.confirmTerminals(guessed.map((s) => s.id));
    } catch (e) {
      confirmError = String(e);
    }
    await loadScans();
  }

  async function deleteDuplicates(scanId: number) {
    editError = "";
    try {
      for (const r of (rowsByScan[scanId] ?? []).filter((x) => x.duplicate))
        await commands.deleteObservation(scanId, r.position);
    } catch (e) {
      editError = String(e);
    }
    await afterRowEdit();
  }

  let table = $state<VisitTable>();

  async function jump(p: Problem) {
    selectedScanId = p.scanId;
    selectedAt =
      p.scanId != null && p.position != null ? { scanId: p.scanId, position: p.position } : null;
    // After the render: the selected row opens its fields, which changes the heights.
    await tick();
    // A screenshot-level line (send failed, tab missing) goes to that screenshot's first row.
    const key = selectedKey ?? rows.find((r) => r.scanId === p.scanId)?.key;
    if (key) table?.scrollToRow(key);
  }

  /** A screenshot in the strip: show its picture and scroll to its first row (selection stays). */
  async function pickScreenshot(id: number) {
    selectedScanId = id;
    selectedAt = null;
    await tick();
    const first = rows.find((r) => r.scanId === id);
    if (first) table?.scrollToRow(first.key);
  }

  function fix(p: Problem) {
    const id = p.scanId;
    if (p.fix === "open-settings") app.view = "settings";
    else if (p.fix === "confirm-terminal") void confirmTerminal();
    else if (id == null) return;
    else if (p.fix === "discard-scan") void discardOne(id);
    else if (p.fix === "delete-duplicates") void deleteDuplicates(id);
    else if (p.fix === "retry") void send([id]);
  }

  const STATE_LABEL = { failed: "failed", sending: "sending", ready: "ready", sent: "sent" };

  const terminalName = (id: number | null) => terminals.find((t) => t.id === id)?.name;

  async function loadScans() {
    try {
      scans = await commands.listScans();
    } catch (e) {
      error = String(e);
    }
  }

  onMount(() => {
    void Promise.all([commands.listTerminals(), commands.listCommodities()]).then(([t, c]) => {
      terminals = [...t].sort((a, b) => a.fullName.localeCompare(b.fullName));
      commodities = c;
    });
    void loadScans();
    // Rust emits this after saving each new Scan.
    const unlisten = listen("scans-changed", () => void loadScans());
    return () => void unlisten.then((f) => f());
  });

  function title(g: ScanSummary[]): string {
    const s = g[0];
    if (!s) return "";
    return terminalName(s.terminalId) ?? s.inventory ?? "Unknown Terminal";
  }
</script>

<svelte:window onkeydown={(e) => big && e.key === "Escape" && (big = false)} />

{#if error}
  <p class="text-destructive">{error}</p>
{:else if scans.length === 0}
  <p class="text-muted-foreground">
    No Scans yet. Take a screenshot of a Terminal's Shop Inventory in game; it shows up here a
    second later.
  </p>
{:else}
  <div class="grid gap-4 lg:grid-cols-[14rem_minmax(0,1fr)] xl:h-full xl:grid-rows-[minmax(0,1fr)]">
    <Panel title="Visits" class="self-start">
      <nav aria-label="Visits">
        {#each groups as g (g[0]?.id)}
          {@const st = visitState(g)}
          <button
            type="button"
            class="block w-full border-b px-4 py-2 text-left text-sm last:border-b-0 hover:bg-white/[0.03] {g ===
            group
              ? SELECTED
              : ''}"
            onclick={() => {
              selected = g.map((s) => s.id);
              selectedAt = null;
              selectedScanId = null;
              big = false;
            }}
          >
            <div class="font-medium">{title(g)}</div>
            <div class="flex items-center justify-between gap-2 {MICRO}">
              <span>{age(g[0]?.takenAt)} · ×{g.length}</span>
              <span
                class={st.state === "failed"
                  ? "text-destructive"
                  : st.state === "fix"
                    ? "text-primary"
                    : ""}
              >
                {st.state === "fix" ? `${st.fix} to check` : STATE_LABEL[st.state]}
              </span>
            </div>
          </button>
        {/each}
      </nav>
    </Panel>
    <!-- Middle: Visit header, Needs attention, table. Right (sticky): screenshots above the picture. -->
    <section
      class="grid gap-4 xl:h-full xl:grid-cols-[minmax(0,1fr)_minmax(24rem,32rem)] xl:grid-rows-[minmax(0,1fr)]"
    >
      <div class="flex min-w-0 flex-col gap-4 xl:h-full">
        <Panel title="Visit // {title(group)}">
          <div class="flex flex-wrap items-center gap-3 px-4 py-3">
            <SearchSelect
              class="w-96 max-w-full min-w-0"
              ariaLabel="Visit Terminal"
              items={terminals.map((t) => ({ id: t.id, label: t.fullName, hint: t.location }))}
              ariaInvalid={visitTerminal == null}
              disabled={allLocked}
              value={visitTerminal}
              allowEmpty
              placeholder="Pick the Terminal…"
              onpick={(id) => void setVisitTerminal(id)}
            />
            {#if !app.status || app.status.hasSecretKey}
              <!-- Not the title attribute: that never shows on keyboard focus. aria-disabled, not
                   disabled: a disabled button gets no hover or focus, so its tooltip couldn't open. -->
              <Tooltip.Provider delayDuration={200}>
                <Tooltip.Root>
                  <Tooltip.Trigger
                    type="button"
                    class={[
                      buttonVariants({ variant: problems.length > 0 ? "outline" : "default" }),
                      "aria-disabled:cursor-not-allowed aria-disabled:opacity-50",
                    ]}
                    aria-disabled={toSend.length === 0}
                    onclick={() => toSend.length > 0 && send()}
                  >
                    Send Visit to UEX ({toSend.length})
                  </Tooltip.Trigger>
                  <Tooltip.Portal>
                    <Tooltip.Content
                      sideOffset={4}
                      class="z-50 max-w-64 rounded-md border bg-popover px-2 py-1 font-sans text-xs text-popover-foreground shadow-md"
                    >
                      Sends this Visit's prices to UEX as a price report (Submission).
                    </Tooltip.Content>
                  </Tooltip.Portal>
                </Tooltip.Root>
              </Tooltip.Provider>
            {/if}
            {#if sending.error}<span class="text-sm text-destructive">{sending.error}</span>{/if}
            {#if confirmError}<span class="text-sm text-destructive">{confirmError}</span>{/if}
            {#if discardError}<span class="text-sm text-destructive">{discardError}</span>{/if}
            {#if editError}<span class="text-sm text-destructive">{editError}</span>{/if}
            <div class="ml-auto flex items-center gap-2">
              {#if confirming === group[0]?.id}
                <span class="text-sm">
                  Discard all {discardable.length}
                  {discardable.length === 1 ? "screenshot" : "screenshots"}?
                </span>
                <Button size="sm" variant="destructive" onclick={discardVisit}>Yes</Button>
                <Button size="sm" variant="ghost" onclick={() => (confirming = null)}>No</Button>
              {:else}
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={discardable.length === 0}
                  onclick={() => (confirming = group[0]?.id ?? null)}
                >
                  Discard Visit
                </Button>
              {/if}
            </div>
            {#if progress.total > 0 && progress.done < progress.total}
              <div
                class="flex basis-full items-center gap-2 font-mono text-xs text-muted-foreground"
              >
                <div class="h-1 w-24 overflow-hidden rounded bg-muted">
                  <div
                    class="h-full bg-amber-500"
                    style="width: {(progress.done / progress.total) * 100}%"
                  ></div>
                </div>
                <span>{progress.done} of {progress.total} sent</span>
                {#if progress.failed > 0}
                  <span class="text-destructive">· {progress.failed} failed</span>
                {/if}
              </div>
            {/if}
          </div>
        </Panel>
        <NeedsAttention lines={problemLines} onjump={jump} onfix={fix} />
        <Panel title="Visit table" class="xl:flex xl:min-h-64 xl:flex-1 xl:flex-col">
          <VisitTable
            bind:this={table}
            {rows}
            scans={group}
            {commodities}
            {selectedKey}
            onselect={selectRow}
            onchange={afterRowEdit}
            ondelete={deleteRow}
            {isPicked}
          />
        </Panel>
      </div>
      <aside class="min-w-0 space-y-3 xl:max-h-full xl:self-start xl:overflow-y-auto">
        <ScreenshotStrip
          scans={ordered}
          {numbers}
          {images}
          {terminals}
          {dups}
          selectedId={pictureId ?? null}
          {isPicked}
          onselect={pickScreenshot}
          oncheck={(id, on) => (picked[id] = on)}
          onedit={editScan}
          ondiscard={discardOne}
        />
        {#if shownId != null && images[shownId]}
          <button
            type="button"
            class="block w-full {big ? 'cursor-zoom-out' : 'cursor-zoom-in'}"
            aria-label={big ? "Show the picture smaller" : "Show the picture bigger"}
            aria-pressed={big}
            onclick={() => (big = !big)}
          >
            <img
              src={big ? (fullImages[shownId] ?? images[shownId]) : images[shownId]}
              alt="{big ? 'Whole' : 'Shop Inventory panel from'} screenshot #{numbers[shownId]}"
              class="mx-auto w-full rounded-md object-contain object-top {big
                ? ''
                : 'max-w-sm xl:max-w-none'}"
            />
          </button>
          <!-- The caption left, Add row right; the open form wraps onto its own line below. -->
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="text-xs text-muted-foreground">Screenshot #{numbers[shownId]}</p>
            {#if pictureScan && !isLocked(pictureScan)}
              <AddRow
                scanId={pictureScan.id}
                scanNumber={numbers[pictureScan.id]}
                {commodities}
                onadded={afterRowEdit}
              />
            {/if}
          </div>
        {:else}
          <p class="text-sm text-muted-foreground">Loading screenshot…</p>
        {/if}
      </aside>
    </section>
  </div>
{/if}
