import { listen } from "@tauri-apps/api/event";
import { readSession } from "#lib/session.js";
import { commands, type Status_Serialize as Status } from "#lib/bindings.js";
import { trackSent, type SendProgress } from "#lib/sendProgress.js";

export type LedgerPick = {
  shipId: number;
  terminalId: number;
  commodityId: number;
  price: number;
  scu: number;
};

export const TABS = ["market", "routes", "ledger", "datarunner"] as const;

/** Shared app state; Rust emits `data-changed` after every sync. */
export const app = $state<{
  status: Status | null;
  /** Settings opens inside the app, below the tab bar. */
  view: "tabs" | "settings";
  tab: (typeof TABS)[number];
  /** Set to open the Market on a commodity or Terminal; the Market clears it. */
  marketPick: { mode: "commodity" | "terminal"; id: number } | null;
  /** Set to open the Quantum Ledger's Log Trade form as a Buy; the Ledger clears it. */
  ledgerPick: LedgerPick | null;
  error: string;
  /** Scan ids of the last Send Visit / Retry, kept while any is still queued. */
  sentIds: number[];
  /** Progress of `sentIds` across all Visits; null when none are remembered. */
  sendProgress: SendProgress | null;
}>({
  status: null,
  view: "tabs",
  // The open tab survives reloads and restarts (a dev rebuild restarts the app); not a setting.
  tab: readSession(
    "tab",
    (v): v is (typeof TABS)[number] => TABS.some((t) => t === v),
    "market",
    localStorage,
  ),
  marketPick: null,
  ledgerPick: null,
  error: "",
  sentIds: [],
  sendProgress: null,
});

/** Remembers `ids` as sent off (adds to the running batch) and recounts the progress. */
export async function addSent(ids: number[] | null): Promise<void> {
  try {
    const scans = await commands.listScans();
    // `ids` null: after a reload, pick up whatever the Submitter is still sending.
    const added = ids ?? scans.filter((s) => s.sendState === "queued").map((s) => s.id);
    ({ ids: app.sentIds, progress: app.sendProgress } = trackSent(app.sentIds, added, scans));
  } catch (e) {
    app.error = String(e);
  }
}

/** Shows a commodity or Terminal in the Market tab. */
export function openInMarket(mode: "commodity" | "terminal", id: number): void {
  app.marketPick = { mode, id };
  app.view = "tabs";
  app.tab = "market";
}

/** Opens the Quantum Ledger's Log Trade form, pre-filled as a Buy. */
export function openInLedger(pick: LedgerPick): void {
  app.ledgerPick = pick;
  app.view = "tabs";
  app.tab = "ledger";
}

export async function loadStatus(): Promise<void> {
  try {
    app.status = await commands.getStatus();
  } catch (e) {
    app.error = String(e);
  }
}

let started = false;
export function startStatus(): void {
  if (started) return;
  started = true;
  void loadStatus();
  void addSent(null);
  void listen("data-changed", () => void loadStatus());
  void listen("trades-changed", () => void loadStatus());
  // Sending progress and new Scans show in the status line.
  void listen("scans-changed", () => {
    void loadStatus();
    if (app.sentIds.length > 0) void addSent([]);
  });
}
