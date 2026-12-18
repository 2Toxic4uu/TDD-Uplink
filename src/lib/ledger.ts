import type { Run_Serialize as Run, Trade_Serialize as Trade } from "#lib/bindings.js";

/** A Run is identified by its first Trade; null while the Run has no Trades. */
export const runKey = (r: Run) => r.tradeIds[0] ?? null;

/** Keeps the selected Run (by first Trade id) when it still exists, else the first Run. */
export function pickRun(runs: Run[], key: number | null): Run | null {
  return runs.find((r) => runKey(r) === key) ?? runs[0] ?? null;
}

/** Form values for the Buy a Run is missing: its first Sell's commodity, just before its first Trade. */
export function missingBuy(
  run: Run,
  trades: Pick<Trade, "id" | "kind" | "commodityId" | "tradedAt">[],
) {
  if (run.soldWithoutBuy <= 0) return null;
  const byId = new Map(trades.map((t) => [t.id, t]));
  const list = run.tradeIds.flatMap((id) => byId.get(id) ?? []);
  const sell = list.find((t) => t.kind === "sell");
  if (!sell || !list[0]) return null;
  return {
    shipId: run.shipId,
    commodityId: sell.commodityId,
    scu: run.soldWithoutBuy,
    environment: run.environment,
    tradedAt: list[0].tradedAt - 1,
  };
}

type ShareFields = Pick<Trade, "kind" | "environment" | "share" | "shareError" | "uexId">;

/** Local LIVE Buy/Sell Trades and failed shares can be shared (PTU and Write-offs never). */
export const isShareable = (t: ShareFields) =>
  t.environment === "LIVE" && t.kind !== "write_off" && (t.share == null || t.share === "failed");

/** The Trade exists on UEX, so edit and delete reach it there. */
export const isOnUex = (t: Pick<Trade, "uexId" | "share">) =>
  t.uexId != null && t.share !== "removed_on_uex";

/** The share-state tag for a Trade; null for a local Trade (unshared is normal). */
export function shareTag(t: Pick<Trade, "share" | "shareError">) {
  switch (t.share) {
    case "shared":
      return { text: "shared", failed: false, title: "" };
    case "queued":
      return { text: "sharing…", failed: false, title: "" };
    case "no_secret_key":
      return { text: "waiting: no secret key", failed: false, title: "" };
    case "not_verified":
      return { text: "waiting: account not verified", failed: false, title: "" };
    case "failed":
      return {
        text: `failed: ${t.shareError ?? "unknown"}`,
        failed: true,
        title: t.shareError ?? "",
      };
    case "removed_on_uex":
      return { text: "removed on UEX", failed: true, title: "" };
    default:
      return null;
  }
}
