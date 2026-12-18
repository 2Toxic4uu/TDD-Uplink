import { describe, expect, it } from "vitest";
import { searchItems } from "./search.js";

const items = [
  { id: 1, label: "Agricium", hint: "AGRI" },
  { id: 2, label: "Ship Ammunition", hint: "SAMM" },
  { id: 3, label: "Laranite", hint: "LARA" },
  { id: 4, label: "Medical Supplies", hint: "MEDS" },
  { id: 5, label: "Scrap Laranite blend", hint: "SLB" },
];

const ids = (q: string) => searchItems(items, q).map((i) => i.id);

describe("searchItems", () => {
  it("finds a commodity by its code, case-insensitive", () => {
    expect(ids("lara")[0]).toBe(3);
    expect(ids("LARA")[0]).toBe(3);
  });
  it("matches several words", () => {
    expect(ids("ship am")).toEqual([2]);
  });
  it("ranks a prefix above a word start above contains", () => {
    expect(ids("lara")).toEqual([3, 5]);
    expect(ids("ran")).toEqual([3, 5]);
    expect(ids("ammu")).toEqual([2]);
  });
  it("empty query keeps the original order", () => {
    expect(ids("  ")).toEqual([1, 2, 3, 4, 5]);
  });
  it("no match gives an empty list", () => {
    expect(ids("zzz")).toEqual([]);
  });
});
