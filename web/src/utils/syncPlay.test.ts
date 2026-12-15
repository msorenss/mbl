import { describe, expect, it } from "vitest";
import { ClockSync, driftAction, groupNotice, groupPositionMs, type WatchGroup } from "./syncPlay";

const group = (patch: Partial<WatchGroup>): WatchGroup => ({
  id: "g",
  name: "Friday",
  hostUserId: 1,
  hostName: "Anna",
  onlyHostControls: false,
  queue: [7],
  index: 0,
  itemId: 7,
  itemTitle: "Heat",
  state: "playing",
  positionMs: 10_000,
  at: 1_000_000,
  finished: false,
  members: [],
  reason: "ready",
  by: null,
  ...patch,
});

describe("watching together", () => {
  it("estimates the server clock from the fastest round trip", () => {
    const clock = new ClockSync();
    expect(clock.offset()).toBe(0);
    clock.add(1000, 6000, 1400); // slow: offset 4800
    clock.add(2000, 7050, 2100); // fast: offset 5000
    expect(clock.offset()).toBe(5000);
    expect(clock.serverNow(10)).toBe(5010);
  });

  it("moves the position on only while playing", () => {
    expect(groupPositionMs(group({}), 1_002_500)).toBe(12_500);
    expect(groupPositionMs(group({}), 999_000)).toBe(10_000);
    expect(groupPositionMs(group({ state: "paused" }), 2_000_000)).toBe(10_000);
  });

  it("seeks for big gaps and nudges the speed for small ones", () => {
    expect(driftAction(10_000, 12_000)).toEqual({ kind: "seek", toMs: 12_000 });
    // A seek that stands still while the server encodes aims that far ahead, at most 10 s.
    expect(driftAction(10_000, 12_000, 1, 1_900)).toEqual({ kind: "seek", toMs: 13_900 });
    expect(driftAction(10_000, 12_000, 1, 60_000)).toEqual({ kind: "seek", toMs: 22_000 });
    expect(driftAction(10_000, 12_000, 1, -5)).toEqual({ kind: "seek", toMs: 12_000 });
    // Small gaps are still closed by speed, without a lead.
    expect(driftAction(10_000, 10_500, 1, 1_900)).toEqual({ kind: "rate", rate: 1.05 });
    expect(driftAction(10_000, 10_500)).toEqual({ kind: "rate", rate: 1.05 });
    expect(driftAction(10_500, 10_000)).toEqual({ kind: "rate", rate: 0.95 });
    expect(driftAction(10_000, 10_030, 1.05)).toEqual({ kind: "rate", rate: 1 });
    expect(driftAction(10_000, 10_080, 1)).toEqual({ kind: "none" });
    // Overshot while catching up: back to normal speed.
    expect(driftAction(10_100, 10_000, 1.05)).toEqual({ kind: "rate", rate: 1 });
  });

  it("says who did what, but not to oneself", () => {
    expect(groupNotice(group({ reason: "pause", by: "Bo" }), "Anna")).toBe("Bo paused");
    expect(groupNotice(group({ reason: "pause", by: "Anna" }), "Anna")).toBe("");
    expect(groupNotice(group({ reason: "buffering", by: "Bo" }))).toBe("Waiting for Bo");
  });
});
