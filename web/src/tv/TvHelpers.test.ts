import { expect, it } from "vitest";
import type { components } from "../api/schema";
import { episodeLabel, progressPercent } from "./TvCard";
import { heroImage } from "./TvItem";
import { tvResults } from "./TvSearch";
import { caretMoves, tvLibraries } from "./TvShell";

type ItemSummary = components["schemas"]["ItemSummary"];
const item = (id: number, kind: ItemSummary["kind"]) =>
  ({ id, kind, title: `t${id}` }) as unknown as ItemSummary;

it("labels episodes and shows progress only for started titles", () => {
  expect(episodeLabel({ kind: "episode", idx: 3, parentIdx: 1 })).toBe("S1 · E3");
  expect(episodeLabel({ kind: "movie", idx: null, parentIdx: null })).toBeNull();
  expect(progressPercent({ viewOffsetMs: 0, durationMs: 1000 })).toBeNull();
  expect(progressPercent({ viewOffsetMs: 250, durationMs: 1000 })).toBe(25);
});

it("leaves a text field from its ends and moves the caret inside it", () => {
  const field = (value: string, at: number | null, to = at) =>
    ({ value, selectionStart: at, selectionEnd: to }) as Parameters<typeof caretMoves>[0];
  expect(caretMoves(field("", 0), "right")).toBe(false);
  expect(caretMoves(field("abba", 4), "right")).toBe(false);
  expect(caretMoves(field("abba", 2), "right")).toBe(true);
  expect(caretMoves(field("abba", 4), "left")).toBe(true);
  expect(caretMoves(field("abba", 0), "left")).toBe(false);
  expect(caretMoves(field("abba", 0, 4), "right")).toBe(true);
  expect(caretMoves(field("a@b", null), "right")).toBe(true);
  expect(caretMoves(field("abba", 2), "down")).toBe(false);
});

it("puts films and shows first in search results", () => {
  const out = tvResults([
    { items: [item(1, "episode"), item(2, "track")] },
    { items: [item(3, "show"), item(4, "movie")] },
  ]);
  expect(out.map((i) => i.id)).toEqual([3, 4, 1, 2]);
});

it("leaves photo libraries out of the TV bar", () => {
  const libs = [
    { id: 1, kind: "movie", name: "Films" },
    { id: 2, kind: "photo", name: "Photos" },
  ] as unknown as Parameters<typeof tvLibraries>[0];
  expect(tvLibraries(libs).map((l) => l.id)).toEqual([1]);
});

it("uses the show's backdrop for an episode without its own", () => {
  expect(
    heroImage({
      artwork: [{ kind: "thumb", id: 9 }],
      inheritedArtwork: [{ kind: "backdrop", id: 5 }],
    } as unknown as Parameters<typeof heroImage>[0]),
  ).toBe("/api/v1/images/5?w=1920");
  expect(
    heroImage({ artwork: [], inheritedArtwork: [] } as unknown as Parameters<typeof heroImage>[0]),
  ).toBeNull();
});
