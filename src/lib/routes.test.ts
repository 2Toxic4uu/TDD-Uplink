import { describe, expect, it } from "vitest";
import { jumpTo, shortMoney, vsAvg } from "./routes.js";

describe("vsAvg", () => {
  it("formats the difference from the average", () => {
    expect(vsAvg(0.153)).toBe("+15% vs average");
    expect(vsAvg(-0.08)).toBe("−8% vs average");
    expect(vsAvg(0.001)).toBe("at average");
    expect(vsAvg(null)).toBe("");
  });
});

describe("shortMoney", () => {
  it("shortens to three digits", () => {
    expect(shortMoney(5_569_704, "en-US")).toBe("¤5.57M");
    expect(shortMoney(14_206, "en-US")).toBe("¤14.2K");
    expect(shortMoney(950, "en-US")).toBe("¤950");
    expect(shortMoney(null)).toBe("");
  });
});

describe("jumpTo", () => {
  it("names the Sell system only when it differs from the Buy system", () => {
    expect(jumpTo("Pyro", "Stanton")).toBe("Stanton");
    expect(jumpTo("Stanton", "Stanton")).toBeNull();
    expect(jumpTo(null, "Stanton")).toBeNull();
    expect(jumpTo("Pyro", undefined)).toBeNull();
  });
});
