import { describe, expect, it } from "vitest";
import { lowerCap, StallWatch } from "./autoQuality";

describe("automatic quality", () => {
  it("steps down to the next limit well below the stream", () => {
    expect(lowerCap(null)).toBe(8_000_000);
    expect(lowerCap(40_000_000)).toBe(20_000_000);
    expect(lowerCap(10_000_000)).toBe(8_000_000);
    expect(lowerCap(8_000_000)).toBe(4_000_000);
    expect(lowerCap(1_100_000)).toBeNull();
  });

  it("asks for less after three stalls or one long one, not right after a seek", () => {
    const watch = new StallWatch({}, 0);
    watch.stalled(5_000);
    expect(watch.resumed(9_000)).toBe(false);
    for (const at of [20_000, 40_000]) {
      watch.stalled(at);
      expect(watch.resumed(at + 1_000)).toBe(false);
    }
    watch.stalled(60_000);
    expect(watch.resumed(61_000)).toBe(true);

    watch.reset(100_000);
    watch.stalled(120_000);
    expect(watch.stillStalled(125_000)).toBe(false);
    expect(watch.stillStalled(128_500)).toBe(true);
    expect(watch.resumed(129_000)).toBe(true);
    // Short hiccups do not count.
    watch.reset(200_000);
    for (const at of [220_000, 230_000, 240_000]) {
      watch.stalled(at);
      expect(watch.resumed(at + 100)).toBe(false);
    }
  });
});
