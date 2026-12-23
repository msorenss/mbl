import { describe, expect, it } from "vitest";
import { orderOptions } from "../components/EpisodeOrderPicker";
import { backdropVideos, themeSongs } from "../components/ThemeMedia";
import { fillDays, hours, latestPlays, mostWatched } from "./Statistics";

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

describe("the library and WebTV in one list", () => {
  const film = { itemId: 7, title: "A Film", kind: "movie", playedMs: 100, users: 1 };
  const video = { title: "Waterloo", kind: "song", site: "youtube.com", playedMs: 50, users: 1 };

  it("ranks the most watched together", () => {
    const rows = mostWatched({
      topTitles: [{ ...film, plays: 2 }],
      topOnline: [
        { ...video, parentTitle: "ABBA", plays: 5 },
        { ...video, title: "A Drama", plays: 2 },
      ],
    });
    expect(rows.map((r) => [r.title, r.itemId, r.from])).toEqual([
      ["ABBA · Waterloo", undefined, "youtube.com"],
      ["A Film", 7, ""],
      ["A Drama", undefined, "youtube.com"],
    ]);
  });

  it("lists the latest plays together, newest first", () => {
    const play = { userId: 1, userName: "admin", playedMs: 1 };
    const rows = latestPlays({
      recent: [{ ...film, ...play, id: 1, startedAt: 10 }],
      recentOnline: [{ ...video, ...play, id: 1, startedAt: 20, method: "directStream" }],
    });
    expect(rows.map((r) => [r.title, r.itemId])).toEqual([
      ["Waterloo", undefined],
      ["A Film", 7],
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
