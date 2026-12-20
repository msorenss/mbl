import { describe, expect, it, vi } from "vitest";
import { castMetadataType } from "./cast";

const items: Record<number, { title: string; parentId: number | null }> = {
  10: { title: "Arrival", parentId: 20 },
  20: { title: "ABBA", parentId: null },
  30: { title: "The Book", parentId: null },
};

vi.mock("../api/client", () => ({
  default: {
    GET: (_path: string, opts: { params: { path: { id: number } } }) =>
      Promise.resolve({ data: items[opts.params.path.id] }),
  },
}));

const { castMetadataFor } = await import("./castMetadata");

describe("Cast metadata", () => {
  it("names a song's artist and album, and a book's authors", async () => {
    expect(await castMetadataFor({ kind: "track", parentId: 10 } as never)).toEqual({
      kind: "music",
      album: "Arrival",
      artist: "ABBA",
    });
    expect(
      await castMetadataFor({ kind: "audiobook", parentId: 30, authors: ["A", "B"] } as never),
    ).toEqual({ kind: "audiobook", artist: "A, B", album: "The Book" });
    expect(await castMetadataFor({ kind: "movie" } as never)).toEqual({});
    expect(await castMetadataFor(undefined)).toEqual({});
  });

  it("picks Cast's metadata type", () => {
    const types = { GENERIC: 0, MUSIC_TRACK: 3, AUDIOBOOK_CHAPTER: 5 };
    expect(castMetadataType("music", types)).toBe(3);
    expect(castMetadataType("audiobook", types)).toBe(5);
    expect(castMetadataType(undefined, types)).toBe(0);
    expect(castMetadataType("audiobook", { GENERIC: 0, MUSIC_TRACK: 3 })).toBe(5);
  });
});
