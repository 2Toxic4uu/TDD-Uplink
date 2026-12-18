import { describe, expect, it } from "vitest";
import { sendProgress, trackSent } from "./sendProgress";

describe("sendProgress", () => {
  const scans = [
    { id: 1, sendState: "sent" },
    { id: 2, sendState: "queued" },
    { id: 3, sendState: "failed" },
    { id: 4, sendState: "queued" },
  ];
  it("counts X of Y and failed", () => {
    expect(sendProgress([1, 2, 3], scans)).toEqual({ total: 3, done: 2, failed: 1 });
  });
  it("ignores unknown ids and other Scans", () => {
    expect(sendProgress([2, 99], scans)).toEqual({ total: 1, done: 0, failed: 0 });
    expect(sendProgress([], scans)).toEqual({ total: 0, done: 0, failed: 0 });
  });
});

describe("trackSent", () => {
  const scans = [
    { id: 1, sendState: "sent" },
    { id: 2, sendState: "queued" },
    { id: 5, sendState: null },
  ];
  it("adds to the running batch and drops ids the store didn't queue", () => {
    expect(trackSent([1], [2, 5], scans)).toEqual({
      ids: [1, 2],
      progress: { total: 2, done: 1, failed: 0 },
    });
  });
  it("forgets the batch once nothing is queued", () => {
    expect(
      trackSent(
        [1, 2],
        [],
        [
          { id: 1, sendState: "sent" },
          { id: 2, sendState: "failed" },
        ],
      ),
    ).toEqual({ ids: [], progress: null });
  });
});
