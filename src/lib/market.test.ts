import { describe, expect, it } from "vitest";
import { sortBy, sortPrices } from "./market.js";

describe("sortBy", () => {
  const rows = [{ v: 2 }, { v: null }, { v: 5 }, { v: 1 }];
  it("puts rows without a value last in both directions", () => {
    expect(sortBy(rows, (r) => r.v, true).map((r) => r.v)).toEqual([5, 2, 1, null]);
    expect(sortBy(rows, (r) => r.v, false).map((r) => r.v)).toEqual([1, 2, 5, null]);
  });
  it("sorts text by name", () => {
    expect(sortBy([{ v: "b" }, { v: "a" }], (r) => r.v, false).map((r) => r.v)).toEqual(["a", "b"]);
  });
});

describe("sortPrices", () => {
  const row = (name: string, sellPrice: number, scu: number | null, typical = false) => ({
    name,
    sellPrice,
    demand: scu == null ? null : { scu, typical },
  });
  const rows = [
    row("unknown", 10, null),
    row("typical", 10, 500, true),
    row("reported", 10, 105),
    row("dearer", 11, null),
  ];
  const names = (col: "sellPrice" | "demandScu", desc: boolean) =>
    sortPrices(rows, col, desc).map((r) => r.name);

  it("puts reported Demand first at the same Sell Price", () => {
    expect(names("sellPrice", true)).toEqual(["dearer", "reported", "unknown", "typical"]);
    expect(names("sellPrice", false)).toEqual(["reported", "unknown", "typical", "dearer"]);
  });
  it("puts unknown Demand last in both directions", () => {
    expect(names("demandScu", true)).toEqual(["typical", "reported", "unknown", "dearer"]);
    expect(names("demandScu", false)).toEqual(["reported", "typical", "unknown", "dearer"]);
  });
});
