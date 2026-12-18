import { describe, expect, it } from "vitest";
import type { Run_Serialize as Run } from "#lib/bindings.js";
import { isOnUex, isShareable, missingBuy, pickRun, shareTag } from "#lib/ledger.js";

const run = (ids: number[], extra: Partial<Run> = {}): Run => ({
  shipId: 1,
  environment: "LIVE",
  tradeIds: ids,
  startedAt: 0,
  endedAt: 0,
  open: false,
  hold: [],
  revenue: null,
  cost: null,
  writtenOff: null,
  profit: null,
  soldWithoutBuy: 0,
  ...extra,
});

describe("pickRun", () => {
  it("keeps the Run with the same first Trade, else the first", () => {
    const runs = [run([5]), run([2])];
    expect(pickRun(runs, 2)).toBe(runs[1]);
    expect(pickRun(runs, 9)).toBe(runs[0]);
    expect(pickRun([], 1)).toBeNull();
  });
});

describe("missingBuy", () => {
  const trades = [
    { id: 1, kind: "sell" as const, commodityId: 7, tradedAt: 100 },
    { id: 2, kind: "sell" as const, commodityId: 8, tradedAt: 110 },
  ];
  it("uses the first Sell and a time just before the first Trade", () => {
    expect(missingBuy(run([1, 2], { soldWithoutBuy: 12 }), trades)).toEqual({
      shipId: 1,
      commodityId: 7,
      scu: 12,
      environment: "LIVE",
      tradedAt: 99,
    });
  });
  it("is null when nothing was sold without a Buy", () => {
    expect(missingBuy(run([1, 2]), trades)).toBeNull();
  });
});

describe("share helpers", () => {
  const base = {
    kind: "buy",
    environment: "LIVE",
    share: null,
    shareError: null,
    uexId: null,
  } as const;
  it("shares local LIVE Buy/Sell and failed ones only", () => {
    expect(isShareable(base)).toBe(true);
    expect(isShareable({ ...base, share: "failed" })).toBe(true);
    expect(isShareable({ ...base, share: "shared" })).toBe(false);
    expect(isShareable({ ...base, share: "queued" })).toBe(false);
    expect(isShareable({ ...base, environment: "PTU" })).toBe(false);
    expect(isShareable({ ...base, kind: "write_off" })).toBe(false);
  });
  it("knows a Trade is on UEX", () => {
    expect(isOnUex({ uexId: 5, share: "shared" })).toBe(true);
    expect(isOnUex({ uexId: 5, share: "removed_on_uex" })).toBe(false);
    expect(isOnUex({ uexId: null, share: null })).toBe(false);
  });
  it("tags share states", () => {
    expect(shareTag({ share: null, shareError: null })).toBeNull();
    expect(shareTag({ share: "failed", shareError: "bad" })).toMatchObject({
      text: "failed: bad",
      failed: true,
    });
    expect(shareTag({ share: "queued", shareError: null })?.text).toBe("sharing…");
  });
});
