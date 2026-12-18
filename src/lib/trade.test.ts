import { describe, expect, it } from "vitest";
import { priceOf, totalOf } from "./trade.js";

describe("linked price and total", () => {
  it("multiplies price by SCU", () => {
    expect(totalOf(10, 5.25)).toBe(53);
    expect(totalOf(576, 1500)).toBe(864000);
  });
  it("divides a typed total by SCU", () => {
    expect(priceOf(10, 53)).toBe(5.3);
    expect(priceOf(3, 100)).toBe(33.33);
  });
  it("has no price without SCU", () => {
    expect(priceOf(0, 100)).toBeNull();
  });
});
