import { describe, expect, it } from "vitest";
import { age, shortAge } from "./age";

describe("age", () => {
  const now = 1_000_000 * 1000;
  it("formats each range", () => {
    expect(age(null, now)).toBe("never");
    expect(age(1_000_000 - 30, now)).toBe("just now");
    expect(age(1_000_000 - 5 * 60, now)).toBe("5 min ago");
    expect(age(1_000_000 - 2 * 3600, now)).toBe("2 h ago");
    expect(age(1_000_000 - 86400, now)).toBe("1 day ago");
    expect(age(1_000_000 - 3 * 86400, now)).toBe("3 days ago");
  });
  it("never shows negative ages", () => {
    expect(age(1_000_000 + 100, now)).toBe("just now");
  });
});

describe("shortAge", () => {
  const now = 1_000_000 * 1000;
  it("formats each range short", () => {
    expect(shortAge(1_000_000 - 30, now)).toBe("now");
    expect(shortAge(1_000_000 - 5 * 60, now)).toBe("5 min");
    expect(shortAge(1_000_000 - 2 * 3600, now)).toBe("2 h");
    expect(shortAge(1_000_000 - 3 * 86400, now)).toBe("3 d");
  });
});
