import type { Demand } from "./bindings.js";

/** Prices older than this are dimmed: UEX data is crowdsourced and goes stale. */
export const STALE_S = 6 * 3600;

/** Sorts by `value`; rows without a value always go last, whichever the direction. */
export function sortBy<T>(rows: T[], value: (r: T) => number | string | null, desc: boolean): T[] {
  return [...rows].sort((a, b) => {
    const x = value(a);
    const y = value(b);
    if (x == null || y == null) return x == null ? (y == null ? 0 : 1) : -1;
    const c = typeof x === "string" ? x.localeCompare(String(y)) : x - (y as number);
    return desc ? -c : c;
  });
}

type PriceSortRow = {
  demand: Demand | null;
  name?: string;
  buyPrice?: number | null;
  sellPrice?: number | null;
  stockScu?: number | null;
  reportedAt?: number;
};

/** SCU as Market and Routes show it: whole boxes, "?" when unknown. */
export const scu = (v: number | null) => (v == null ? "?" : Math.floor(v).toLocaleString());

export type PriceSortCol = Exclude<keyof PriceSortRow, "demand"> | "demandScu";

/** A Market price table's order. At the same Sell Price, reported Demand goes first. */
export function sortPrices<T extends PriceSortRow>(
  rows: T[],
  col: PriceSortCol,
  desc: boolean,
): T[] {
  // sortBy is stable, so this order survives among equal Sell Prices.
  const guessed = (r: T) => Number(r.demand?.typical ?? true);
  return sortBy(
    col === "sellPrice" ? [...rows].sort((a, b) => guessed(a) - guessed(b)) : rows,
    (r) => (col === "demandScu" ? r.demand?.scu : r[col]) ?? null,
    desc,
  );
}
