import { describe, expect, it } from "vitest";
import { SELECTED, visitRowClass } from "./styles.js";

describe("visitRowClass", () => {
  it("keeps the amber tint on a flagged row even when selected", () => {
    const flagged = { duplicate: false, flagged: true };
    expect(visitRowClass(flagged, false)).toContain("bg-primary/");
    expect(visitRowClass(flagged, true)).toContain("bg-primary/");
    expect(visitRowClass(flagged, true)).toContain("shadow-");
  });

  it("keeps the red tint on a duplicate row even when selected", () => {
    const dup = { duplicate: true, flagged: true };
    expect(visitRowClass(dup, false)).toContain("bg-destructive/");
    expect(visitRowClass(dup, true)).toContain("bg-destructive/");
    expect(visitRowClass(dup, true)).toContain("shadow-");
  });

  it("uses SELECTED only for unflagged non-duplicate rows", () => {
    const clean = { duplicate: false, flagged: false };
    expect(visitRowClass(clean, false)).toBe("");
    expect(visitRowClass(clean, true)).toBe(SELECTED);
  });
});
