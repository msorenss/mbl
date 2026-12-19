import { describe, expect, it } from "vitest";
import { usdbFacts } from "./UsdbKaraoke";

describe("usdbFacts", () => {
  it("lists what is known about a USDB song", () => {
    expect(
      usdbFacts({
        id: 1,
        artist: "Nobody",
        title: "Made Up",
        language: "English",
        year: "1999",
        edition: "SingStar",
        golden: true,
        views: 42,
      }),
    ).toBe("English · 1999 · SingStar · Golden notes · 42 views");
  });

  it("leaves out what is missing", () => {
    expect(usdbFacts({ id: 2, artist: "A", title: "B", golden: false, views: 1 })).toBe("1 view");
  });
});
