import { describe, expect, it } from "vitest";
import { lyricsOffsetChoices, lyricsOffsetLabel } from "./lyricsTiming";

describe("lyrics timing", () => {
  it("offers the steps in order and keeps an odd current value", () => {
    const choices = lyricsOffsetChoices(1750);
    expect(choices).toContain(1750);
    expect(choices).toEqual([...choices].sort((a, b) => a - b));
    expect(lyricsOffsetChoices(0).filter((ms) => ms === 0)).toHaveLength(1);
    // From the last step too, small ones go both ways.
    expect(lyricsOffsetChoices(-5000)).toEqual(expect.arrayContaining([-5500, -5100, -4750]));
  });

  it("counts from where MBL matched the words", () => {
    const choices = lyricsOffsetChoices(-5000, -5000);
    expect(choices).toEqual(expect.arrayContaining([-10000, -5100, -5000, -4750, 0]));
    expect(choices.map((ms) => lyricsOffsetLabel(ms - -5000))).toContain("On time");
    expect(Math.min(...lyricsOffsetChoices(-29000, -29000))).toBeGreaterThanOrEqual(-30000);
  });

  it("says which way the words move", () => {
    expect(lyricsOffsetLabel(0)).toBe("On time");
    expect(lyricsOffsetLabel(500)).toBe("Words 0.5 s later");
    expect(lyricsOffsetLabel(-250)).toBe("Words 0.25 s earlier");
    expect(lyricsOffsetLabel(-2000)).toBe("Words 2 s earlier");
    expect(lyricsOffsetLabel(1750)).toBe("Words 1.75 s later");
  });
});
