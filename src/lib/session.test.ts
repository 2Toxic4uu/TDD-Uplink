import { beforeEach, expect, it } from "vitest";
import { readSession, writeSession } from "./session.js";

const store = new Map<string, string>();
beforeEach(() => {
  store.clear();
  (globalThis as { sessionStorage?: unknown }).sessionStorage = {
    getItem: (k: string) => store.get(k) ?? null,
    setItem: (k: string, v: string) => void store.set(k, v),
  };
});
const isStr = (v: unknown): v is string => typeof v === "string";

it("round-trips a stored value", () => {
  writeSession("k", "ledger");
  expect(readSession("k", isStr, "market")).toBe("ledger");
});
it("falls back when missing, invalid or corrupt", () => {
  expect(readSession("k", isStr, "market")).toBe("market");
  writeSession("k", 5);
  expect(readSession("k", isStr, "market")).toBe("market");
  store.set("k", "{oops");
  expect(readSession("k", isStr, "market")).toBe("market");
});
