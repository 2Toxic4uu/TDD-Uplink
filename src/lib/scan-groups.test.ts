import { describe, expect, it } from "vitest";
import type {
  ObservationRow_Serialize as ObservationRow,
  ScanSummary_Serialize as ScanSummary,
} from "#lib/bindings.js";
import {
  groupScans,
  needsAttention,
  screenshotNumbers,
  sendable,
  visitRows,
  allDuplicateScans,
  visitProblems,
  groupProblems,
  visitState,
} from "./scan-groups.js";

const scan = (id: number, takenAt: number, terminalId: number | null, environment = "LIVE") =>
  ({
    id,
    environment,
    takenAt,
    terminalId,
    tab: "sell",
    inventory: null,
    inventoryIsShip: false,
    terminalGuessed: false,
    rows: 1,
    flagged: 0,
    duplicates: 0,
    sendState: null,
    sendError: null,
  }) satisfies ScanSummary;

describe("groupScans", () => {
  it("groups a Terminal's Scans taken close together", () => {
    const ids = groupScans([
      scan(4, 5000, 7),
      scan(3, 4900, 7),
      scan(2, 4000, 7), // 15 min after #3: still together
      scan(1, 1000, 7), // 50 min gap: new group
    ]).map((g) => g.map((s) => s.id));
    expect(ids).toEqual([[4, 3, 2], [1]]);
  });

  it("keeps unknown Terminals, other Terminals and PTU apart", () => {
    const ids = groupScans([
      scan(5, 500, null),
      scan(4, 400, null),
      scan(3, 300, 7),
      scan(2, 200, 8),
      scan(1, 100, 8, "PTU"),
    ]).map((g) => g.map((s) => s.id));
    expect(ids).toEqual([[5], [4], [3], [2], [1]]);
  });
});

describe("guessed Terminal", () => {
  it("joins the Visit but needs confirming before it can be sent", () => {
    const guessed = { ...scan(2, 200, 7), terminalGuessed: true };
    const ids = groupScans([scan(3, 300, 7), guessed, scan(1, 100, 7)]).map((g) =>
      g.map((s) => s.id),
    );
    expect(ids).toEqual([[3, 2, 1]]);
    expect(needsAttention(guessed)).toBe(true);
    expect(sendable(guessed)).toBe(false);
  });
});

describe("needsAttention and sendable", () => {
  it("flags Scans that need the player, and only ready ones can be sent", () => {
    const flagged = { ...scan(1, 100, 7), flagged: 2 };
    const noTab = { ...scan(2, 100, 7), tab: null };
    const failed = { ...scan(3, 100, 7), sendState: "failed" };
    const ready = scan(4, 100, 7);
    const sent = { ...scan(5, 100, 7), sendState: "sent", flagged: 1 };
    const queued = { ...scan(6, 100, 7), sendState: "queued" };
    const all = [flagged, noTab, failed, ready, sent, queued];
    expect(all.map(needsAttention)).toEqual([true, true, true, false, false, false]);
    expect(all.map(sendable)).toEqual([true, false, true, true, false, false]);
  });
});

const row = (
  position: number,
  commodityId: number | null,
  price: number | null = 10,
  duplicate = false,
) =>
  ({
    position,
    nameRead: `c${commodityId}`,
    commodityId,
    scu: null,
    level: null,
    price,
    flagged: false,
    duplicate,
    byHand: false,
    uexPrice: null,
    uexReportedAt: null,
  }) satisfies ObservationRow;

describe("visitRows", () => {
  it("numbers screenshots oldest first, ties by id", () => {
    const v = [scan(3, 200, 7), scan(1, 100, 7), scan(2, 100, 7)];
    expect(screenshotNumbers(v)).toEqual({ 1: 1, 2: 2, 3: 3 });
  });

  it("lists every row, a duplicate right below the first read", () => {
    const v = [scan(3, 300, 7), scan(2, 200, 7), scan(1, 100, 7)];
    const out = visitRows(v, {
      1: [row(0, 5, 1), row(1, 6)],
      2: [row(0, 5, 2, true)],
      3: [row(0, 5, 3, true)],
    });
    expect(out.map((r) => [r.key, r.screenshot, r.row.duplicate])).toEqual([
      ["1:0", 1, false],
      ["2:0", 2, true],
      ["3:0", 3, true],
      ["1:1", 1, false],
    ]);
  });

  it("breaks takenAt ties by id", () => {
    const out = visitRows([scan(2, 100, 7), scan(1, 100, 7)], {
      1: [row(0, 5, 1)],
      2: [row(0, 5, 2)],
    });
    expect(out[0]).toMatchObject({ scanId: 1, screenshot: 1 });
  });

  it("keeps the same commodity on two tabs as two rows, buy first", () => {
    const sell = scan(1, 100, 7);
    const buy = { ...scan(2, 200, 7), tab: "buy" };
    const out = visitRows([buy, sell], { 1: [row(0, 5)], 2: [row(0, 5)] });
    expect(out.map((r) => r.key)).toEqual(["2:0", "1:0"]);
  });

  it("does not merge unmatched rows or Scans without a tab", () => {
    const a = { ...scan(1, 100, 7), tab: null };
    const b = { ...scan(2, 200, 7), tab: null };
    const c = scan(3, 300, 7);
    const out = visitRows([c, b, a], {
      1: [row(0, 5)],
      2: [row(0, 5)],
      3: [row(0, null), row(1, null)],
    });
    expect(out.map((r) => r.key)).toEqual(["3:0", "3:1", "1:0", "2:0"]);
  });

  it("skips Scans whose rows are not loaded", () => {
    expect(visitRows([scan(1, 100, 7)], {})).toEqual([]);
  });
});

describe("allDuplicateScans", () => {
  it("lists editable Scans where every row is a duplicate", () => {
    const v = [
      scan(1, 100, 7),
      scan(2, 200, 7),
      { ...scan(3, 300, 7), sendState: "sent" },
      scan(4, 400, 7),
    ];
    const out = allDuplicateScans(v, {
      1: [row(0, 5, 1, true)],
      2: [row(0, 5, 1, true), row(1, 6)],
      3: [row(0, 5, 1, true)],
      4: [],
    });
    expect(out.map((s) => s.id)).toEqual([1]);
  });
});

describe("visitProblems", () => {
  const kinds = (v: ScanSummary[], rows: Record<number, ObservationRow[]>, key = true) =>
    visitProblems(v, rows, key).map((p) => p.kind);

  it("orders Visit-wide, then screenshot, then row problems", () => {
    const v = [
      { ...scan(1, 100, 7), tab: null },
      { ...scan(2, 200, 7), terminalGuessed: true },
    ];
    const rows = { 1: [{ ...row(0, 5), flagged: true }, row(1, 5, 10, true)] };
    expect(kinds(v, rows, false)).toEqual([
      "no-secret-key",
      "terminal-guessed",
      "tab-missing",
      "unsure",
      "duplicates",
    ]);
  });

  it("groups per kind and screenshot with a count and the first row", () => {
    const v = [scan(1, 100, 7), scan(2, 200, 7)];
    const rows = {
      1: [row(0, 5), row(3, 5, 10, true), row(4, 6, 10, true)],
      2: [row(0, null, null), row(1, 8, null)],
    };
    const p = visitProblems(v, rows, true);
    expect(p.map((x) => [x.id, x.count, x.position])).toEqual([
      ["missing:2", 2, 0],
      ["duplicates:1", 2, 3],
    ]);
    expect(p[1]?.red).toBe(true);
    expect(p[0]?.red).toBe(false);
  });

  it("flags a screenshot that only repeats rows", () => {
    const v = [scan(1, 100, 7)];
    expect(kinds(v, { 1: [row(0, 5, 10, true)] })).toEqual(["only-duplicates", "duplicates"]);
  });

  it("is empty when every Scan is sent", () => {
    const v = [{ ...scan(1, 100, 7), sendState: "sent" }];
    expect(kinds(v, { 1: [row(0, null, null)] }, false)).toEqual([]);
  });

  it("still shows a failed send next to sent Scans, with the error", () => {
    const v = [
      { ...scan(1, 100, 7), sendState: "sent" },
      { ...scan(2, 200, 7), sendState: "failed", sendError: "Nope" },
    ];
    const p = visitProblems(v, {}, true);
    expect(p.map((x) => x.kind)).toEqual(["send-failed"]);
    expect(p[0]?.text).toContain("Nope");
    expect(p[0]?.fix).toBe("retry");
  });
});

describe("groupProblems", () => {
  it("makes one line per kind with the screenshot numbers", () => {
    const v = [scan(1, 100, 7), scan(2, 200, 7), scan(3, 300, 7), scan(4, 400, 7)];
    const rows = {
      1: [
        { ...row(0, 5), flagged: true },
        { ...row(1, 6), flagged: true },
      ],
      2: [{ ...row(0, 5), flagged: true }, row(1, null, null)],
      3: [row(0, null, null)],
      4: [{ ...row(0, 5), flagged: true }],
    };
    const lines = groupProblems(v, visitProblems(v, rows, true));
    expect(lines.map((l) => [l.text, l.items.map((i) => i.number)])).toEqual([
      ["4 unsure rows on screenshots", [1, 2, 4]],
      ["2 rows missing a commodity or price on screenshots", [2, 3]],
    ]);
  });

  it("keeps Visit-wide lines and sums a single screenshot", () => {
    const v = [{ ...scan(1, 100, 7), terminalGuessed: true }];
    const lines = groupProblems(v, visitProblems(v, { 1: [row(0, 5, 10, true)] }, false));
    expect(lines.map((l) => l.text)).toEqual([
      "Sending to UEX needs your UEX secret key.",
      "Terminal taken from the previous screenshot (1 screenshot)",
      "Only repeats rows read earlier on screenshot",
      "1 duplicate row on screenshot",
    ]);
    expect(lines[3]?.red).toBe(true);
    expect(lines[3]?.fix).toBe("delete-duplicates");
  });
});

describe("visitState", () => {
  it("picks failed over fix over sending over ready over sent", () => {
    const failed = { ...scan(1, 1, 7), sendState: "failed" };
    const flagged = { ...scan(2, 2, 7), flagged: 2 };
    const queued = { ...scan(3, 3, 7), sendState: "queued" };
    const sent = { ...scan(4, 4, 7), sendState: "sent" };
    expect(visitState([failed, flagged]).state).toBe("failed");
    expect(visitState([flagged, queued])).toEqual({ state: "fix", fix: 1 });
    expect(visitState([queued, scan(5, 5, 7)]).state).toBe("sending");
    expect(visitState([scan(5, 5, 7), sent]).state).toBe("ready");
    expect(visitState([sent]).state).toBe("sent");
    expect(visitState([{ ...scan(6, 6, 7), tab: null }]).fix).toBe(1);
    // N counts screenshots: flagged duplicates in one screenshot are one, never two.
    const dup = { ...scan(5, 5, 7), flagged: 2, duplicates: 2 };
    expect(visitState([dup, { ...scan(7, 7, 7), duplicates: 1 }])).toEqual({
      state: "fix",
      fix: 2,
    });
  });
});
