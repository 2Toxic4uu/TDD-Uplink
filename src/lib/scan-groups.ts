import type {
  ObservationRow_Serialize as ObservationRow,
  ScanSummary_Serialize as ScanSummary,
} from "#lib/bindings.js";

/** Scans of one Terminal taken within this many seconds of each other are reviewed together. */
export const GROUP_GAP_S = 15 * 60;

/**
 * Groups Scans (newest first, as `listScans` returns them) for review. A Scan
 * without a Terminal stays on its own until the player picks one.
 */
export function groupScans(scans: ScanSummary[]): ScanSummary[][] {
  const groups: ScanSummary[][] = [];
  for (const s of scans) {
    const g = groups.at(-1);
    const last = g?.at(-1);
    if (
      g &&
      last &&
      s.terminalId != null &&
      s.terminalId === last.terminalId &&
      s.environment === last.environment &&
      last.takenAt - s.takenAt <= GROUP_GAP_S
    ) {
      g.push(s);
    } else {
      groups.push([s]);
    }
  }
  return groups;
}

/** Can be queued: a confirmed Terminal and a tab, and it isn't queued or sent already. */
export function sendable(s: ScanSummary): boolean {
  return (
    s.terminalId != null &&
    !s.terminalGuessed &&
    s.tab != null &&
    s.sendState !== "queued" &&
    s.sendState !== "sent"
  );
}

/** Missing or unconfirmed Terminal, missing tab, flagged rows, or sending failed. */
export function needsAttention(s: ScanSummary): boolean {
  return (
    s.sendState === "failed" ||
    (s.sendState == null &&
      (s.terminalId == null || s.terminalGuessed || s.tab == null || s.flagged > 0))
  );
}

export type VisitRow = {
  /** `${scanId}:${position}`. */
  key: string;
  tab: string | null; // the source Scan's tab
  scanId: number;
  screenshot: number; // 1-based number of the source Scan inside the Visit, oldest = 1
  row: ObservationRow;
};

const oldestFirst = (a: ScanSummary, b: ScanSummary) => a.takenAt - b.takenAt || a.id - b.id;

/** 1-based screenshot numbers by Scan id, oldest first (takenAt, then id). */
export function screenshotNumbers(visit: ScanSummary[]): Record<number, number> {
  const out: Record<number, number> = {};
  [...visit].sort(oldestFirst).forEach((s, i) => (out[s.id] = i + 1));
  return out;
}

/**
 * Every row of the Visit's Scans. Which one is a duplicate (`row.duplicate`) is decided in
 * Rust, the same rule Send uses. A duplicate sits right below the first read of its commodity.
 */
export function visitRows(
  visit: ScanSummary[],
  rowsByScan: Record<number, ObservationRow[]>,
): VisitRow[] {
  const numbers = screenshotNumbers(visit);
  const groups = new Map<string, VisitRow[]>();
  for (const s of [...visit].sort(oldestFirst)) {
    for (const row of [...(rowsByScan[s.id] ?? [])].sort((a, b) => a.position - b.position)) {
      const key = `${s.id}:${row.position}`;
      const group = row.commodityId != null && s.tab != null ? `${s.tab}:${row.commodityId}` : key;
      const list = groups.get(group) ?? [];
      list.push({ key, tab: s.tab, scanId: s.id, screenshot: numbers[s.id] ?? 0, row });
      groups.set(group, list); // keeps the first-appearance order
    }
  }
  const rank = (t: string | null) => (t === "buy" ? 0 : t === "sell" ? 1 : 2);
  return [...groups.values()].flat().sort((a, b) => rank(a.tab) - rank(b.tab)); // stable
}

/** Scans (not locked) whose every row is a duplicate: worth discarding as a whole. */
export function allDuplicateScans(
  visit: ScanSummary[],
  rowsByScan: Record<number, ObservationRow[]>,
): ScanSummary[] {
  return visit.filter((s) => {
    const rows = rowsByScan[s.id];
    return (
      rows != null &&
      rows.length > 0 &&
      rows.every((r) => r.duplicate) &&
      s.sendState !== "queued" &&
      s.sendState !== "sent"
    );
  });
}

export type ProblemKind =
  | "no-secret-key"
  | "terminal-guessed"
  | "terminal-missing"
  | "tab-missing"
  | "send-failed"
  | "only-duplicates"
  | "unsure"
  | "missing"
  | "duplicates";

/** The quick fix a Needs attention line offers, where the code already has one. */
export type ProblemFix =
  "open-settings" | "confirm-terminal" | "discard-scan" | "delete-duplicates" | "retry";

export type Problem = {
  /** Unique within the Visit; a stable `each` key. */
  id: string;
  kind: ProblemKind;
  /** Visit-wide, one screenshot, or rows of one screenshot. */
  scope: "visit" | "screenshot" | "row";
  /** Red (duplicates, failed send) or amber. */
  red: boolean;
  text: string;
  /** The screenshot the line selects; null for Visit-wide lines without one. */
  scanId: number | null;
  /** The first row of this problem, selected on click. */
  position: number | null;
  count: number;
  fix: ProblemFix | null;
};

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/**
 * Everything that stops a clean Submission, one line per kind per screenshot with a count.
 * Order: Visit-wide, then screenshots, then row problems (each by screenshot number).
 * A fully sent Visit has none; a failed send keeps its Scan out of "fully sent".
 */
export function visitProblems(
  visit: ScanSummary[],
  rowsByScan: Record<number, ObservationRow[]>,
  hasSecretKey: boolean,
): Problem[] {
  if (visit.every((s) => s.sendState === "sent")) return [];
  const numbers = screenshotNumbers(visit);
  // Locked Scans (queued, sent) can't be edited, so they carry no problems.
  const open = [...visit]
    .filter((s) => s.sendState !== "queued" && s.sendState !== "sent")
    .sort((a, b) => (numbers[a.id] ?? 0) - (numbers[b.id] ?? 0));
  const out: Problem[] = [];
  const nr = (s: ScanSummary) => `Screenshot #${numbers[s.id]}`;

  if (!hasSecretKey)
    out.push({
      id: "no-secret-key",
      kind: "no-secret-key",
      scope: "visit",
      red: false,
      text: "Sending to UEX needs your UEX secret key.",
      scanId: null,
      position: null,
      count: 1,
      fix: "open-settings",
    });
  const guessed = open.filter((s) => s.terminalGuessed);
  if (guessed[0])
    out.push({
      id: "terminal-guessed",
      kind: "terminal-guessed",
      scope: "visit",
      red: false,
      text: `Terminal taken from the previous screenshot (${plural(guessed.length, "screenshot")})`,
      scanId: guessed[0].id,
      position: null,
      count: guessed.length,
      fix: "confirm-terminal",
    });
  const noTerminal = open.filter((s) => s.terminalId == null);
  if (noTerminal[0])
    out.push({
      id: "terminal-missing",
      kind: "terminal-missing",
      scope: "visit",
      red: false,
      text: `Terminal missing (${plural(noTerminal.length, "screenshot")})`,
      scanId: noTerminal[0].id,
      position: null,
      count: noTerminal.length,
      fix: null,
    });

  const line = (s: ScanSummary, p: Omit<Problem, "id" | "scanId" | "position" | "count">) => ({
    id: `${p.kind}:${s.id}`,
    scanId: s.id,
    position: null as number | null,
    count: 1,
    ...p,
  });
  for (const s of open) {
    if (s.tab == null)
      out.push(
        line(s, {
          kind: "tab-missing",
          scope: "screenshot",
          red: false,
          text: `${nr(s)} · tab missing`,
          fix: null,
        }),
      );
    if (s.sendState === "failed")
      out.push(
        line(s, {
          kind: "send-failed",
          scope: "screenshot",
          red: true,
          text: `${nr(s)} · send failed: ${s.sendError ?? "unknown reason"}`,
          fix: "retry",
        }),
      );
  }
  for (const s of allDuplicateScans(open, rowsByScan))
    out.push(
      line(s, {
        kind: "only-duplicates",
        scope: "screenshot",
        red: true,
        text: `${nr(s)} · only repeats rows read earlier in this Visit`,
        fix: "discard-scan",
      }),
    );

  // Row problems. A duplicate is judged on its own; the others only on rows that will be sent.
  for (const kind of ["unsure", "missing", "duplicates"] as const) {
    for (const s of open) {
      const rows = [...(rowsByScan[s.id] ?? [])].sort((a, b) => a.position - b.position);
      const gone = (r: ObservationRow) => r.commodityId == null || r.price == null;
      const hit = rows.filter((r) =>
        kind === "duplicates"
          ? r.duplicate
          : !r.duplicate && (kind === "missing" ? gone(r) : r.flagged && !gone(r)),
      );
      if (!hit[0]) continue;
      const text = {
        unsure: plural(hit.length, "unsure row"),
        missing: `${plural(hit.length, "row")} missing a commodity or price`,
        duplicates: plural(hit.length, "duplicate row"),
      }[kind];
      out.push({
        id: `${kind}:${s.id}`,
        kind,
        scope: "row",
        red: kind === "duplicates",
        text: `${nr(s)} · ${text}`,
        scanId: s.id,
        position: hit[0].position,
        count: hit.length,
        fix: kind === "duplicates" ? "delete-duplicates" : null,
      });
    }
  }
  return out;
}

/** One Needs attention line: a per-Visit problem, or one kind across several screenshots. */
export type ProblemLine = {
  id: string;
  red: boolean;
  /** For a grouped line this ends in "on screenshot(s)"; the numbers follow as links. */
  text: string;
  fix: ProblemFix | null;
  /** The problems behind the line, in screenshot order. `number` is set on grouped lines only. */
  items: { number: number | null; problem: Problem }[];
};

const GROUPED: Partial<Record<ProblemKind, (n: number) => string>> = {
  "tab-missing": () => "Tab missing",
  "only-duplicates": () => "Only repeats rows read earlier",
  unsure: (n) => plural(n, "unsure row"),
  missing: (n) => `${plural(n, "row")} missing a commodity or price`,
  duplicates: (n) => plural(n, "duplicate row"),
};

/**
 * Folds the per-screenshot problems into one line per kind (Visit-wide ones and failed sends
 * stay as they are). Lines keep the order of their first problem.
 */
export function groupProblems(visit: ScanSummary[], problems: Problem[]): ProblemLine[] {
  const numbers = screenshotNumbers(visit);
  const out: ProblemLine[] = [];
  const byKind = new Map<ProblemKind, ProblemLine>();
  for (const p of problems) {
    const text = GROUPED[p.kind];
    const number = p.scanId == null ? null : (numbers[p.scanId] ?? null);
    if (!text || number == null) {
      out.push({
        id: p.id,
        red: p.red,
        text: p.text,
        fix: p.fix,
        items: [{ number: null, problem: p }],
      });
      continue;
    }
    let line = byKind.get(p.kind);
    if (!line) {
      line = { id: p.kind, red: p.red, text: "", fix: p.fix, items: [] };
      byKind.set(p.kind, line);
      out.push(line);
    }
    line.items.push({ number, problem: p });
  }
  for (const [kind, line] of byKind) {
    const rows = line.items.reduce((n, i) => n + i.problem.count, 0);
    line.text = `${GROUPED[kind]?.(rows)} on ${line.items.length === 1 ? "screenshot" : "screenshots"}`;
  }
  return out;
}

/**
 * The one state a Visit shows in the list: failed > "N to check" > sending > ready > sent.
 * N counts the unsent screenshots with anything in Needs attention (a Terminal or tab problem,
 * flagged rows, duplicate rows), so it never counts one row twice.
 */
export function visitState(visit: ScanSummary[]): {
  state: "failed" | "fix" | "sending" | "ready" | "sent";
  fix: number;
} {
  const fix = visit.filter(
    (s) =>
      s.sendState == null &&
      (s.terminalId == null ||
        s.terminalGuessed ||
        s.tab == null ||
        s.flagged > 0 ||
        s.duplicates > 0),
  ).length;
  const any = (state: string) => visit.some((s) => s.sendState === state);
  const state = any("failed")
    ? "failed"
    : fix > 0
      ? "fix"
      : any("queued")
        ? "sending"
        : visit.every((s) => s.sendState === "sent")
          ? "sent"
          : "ready";
  return { state, fix };
}
