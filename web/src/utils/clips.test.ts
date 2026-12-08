import { describe, expect, it } from "vitest";
import { clipFromSearch, clipLink, clock } from "./clips";

describe("clips", () => {
  it("reads and writes clip links", () => {
    expect(clipFromSearch("?t=62.5&end=92")).toEqual({ startMs: 62_500, endMs: 92_000 });
    expect(clipFromSearch("?t=10")).toEqual({ startMs: 10_000, endMs: Number.POSITIVE_INFINITY });
    expect(clipFromSearch("?t=50&end=40")).toBeNull();
    expect(clipFromSearch("?t=0&end=900")).toBeNull();
    expect(clipFromSearch("?t=-1")).toBeNull();
    expect(clipFromSearch("")).toBeNull();
    expect(clipLink("https://mbl.example", 7, { startMs: 62_500, endMs: 92_000 })).toBe(
      "https://mbl.example/item/7?t=62.5&end=92",
    );
    expect(clock(3_723_000)).toBe("1:02:03");
    expect(clock(65_000)).toBe("1:05");
  });
});
