import { describe, expect, it } from "vitest";
import { orderOptions } from "../components/EpisodeOrderPicker";
import { backdropVideos, themeSongs } from "../components/ThemeMedia";
import { fillDays, hours } from "./Statistics";

describe("statistics helpers", () => {
  it("formats watch time", () => {
    expect(hours(45 * 60_000)).toBe("45 min");
    expect(hours(3 * 3_600_000)).toBe("3 h");
    expect(hours(200 * 60_000)).toBe("3 h 20 min");
  });

  it("fills days without plays with zero", () => {
    const days = fillDays(
      [{ day: "2026-12-09", plays: 3, playedMs: 1000 }],
      3,
      new Date(2026, 11, 10),
    );
    expect(days.map((d) => [d.day, d.plays])).toEqual([
      ["2026-12-08", 0],
      ["2026-12-09", 3],
      ["2026-12-10", 0],
    ]);
  });
});

describe("theme media and episode orders", () => {
  const extra = (kind: string, id: number) => ({ id, title: kind, kind, partId: id * 10 });

  it("picks theme songs and backdrop videos out of the extras", () => {
    const extras = [extra("trailer", 1), extra("theme", 2), extra("backdrop", 3)];
    expect(themeSongs(extras).map((e) => e.id)).toEqual([2]);
    expect(backdropVideos(extras).map((e) => e.id)).toEqual([3]);
  });

  it("offers the built-in orders and TMDB's groups", () => {
    const options = orderOptions([
      { id: "abc", name: "DVD Order", kind: "dvd", episodes: 24, seasons: 2 },
    ]);
    expect(options.map((o) => o.value)).toEqual(["aired", "absolute", "dvd", "abc"]);
    expect(options[3].label).toContain("DVD Order");
  });
});
