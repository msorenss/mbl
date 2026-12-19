import { describe, expect, it } from "vitest";
import type { components } from "../api/schema";
import { albumOrder, albumQueue, totalLength, trackTime } from "./MusicDetail";

type ItemSummary = components["schemas"]["ItemSummary"];
type ItemDetail = components["schemas"]["ItemDetail"];

const track = (id: number, title: string, idx: number | null, disc: number | null = null) =>
  ({ id, title, idx, parentIdx: disc, kind: "track" }) as unknown as ItemSummary;

describe("music helpers", () => {
  it("orders tracks by disc, then number, then title", () => {
    const tracks = [
      track(1, "B", 1, 2),
      track(2, "Z", 2, 1),
      track(3, "A", 1, 1),
      track(4, "Untitled b", null),
      track(5, "Untitled a", null),
    ];
    expect(albumOrder(tracks).map((t) => t.id)).toEqual([5, 4, 3, 2, 1]);
  });

  it("formats track and album lengths", () => {
    expect(trackTime(187_400)).toBe("3:07");
    expect(trackTime(null)).toBe("");
    expect(totalLength(30 * 60_000)).toBe("30 min");
    expect(totalLength(65 * 60_000)).toBe("1 h 5 min");
  });

  it("queues an album's tracks with the album for gapless order", () => {
    const album = { id: 9, title: "Duis" } as unknown as ItemDetail;
    const queue = albumQueue([track(1, "Ea1", 1), track(2, "Watch The", 2)], album);
    expect(queue).toEqual([
      { itemId: 1, initialStartMs: 0, title: "Ea1", subtitle: "Duis", albumId: 9 },
      { itemId: 2, initialStartMs: 0, title: "Watch The", subtitle: "Duis", albumId: 9 },
    ]);
  });
});

describe("MusicBrainz facts", () => {
  it("names the type and the artist's country and years", async () => {
    const { artistFacts, eyebrow } = await import("./MusicDetail");
    expect(eyebrow("album", { kind: "EP", secondaryTypes: "Live" })).toBe("EP · Live");
    expect(eyebrow("artist", { kind: "Group" })).toBe("Group");
    expect(eyebrow("artist", { kind: "Person" })).toBe("Artist");
    expect(eyebrow("album", null)).toBe("Album");
    expect(
      artistFacts({ kind: "Group", country: "SE", beginDate: "1972", endDate: "1982-12-11" }, "en"),
    ).toEqual(["Sweden", "1972–1982"]);
    expect(artistFacts({ kind: "Person", beginDate: "1981-04-02" }, "en")).toEqual(["b. 1981"]);
    expect(artistFacts({ kind: "Group", beginDate: "2001" }, "en")).toEqual(["2001–"]);
  });
});
