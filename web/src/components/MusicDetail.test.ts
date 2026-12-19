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
