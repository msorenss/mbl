import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import type { components } from "../api/schema";
import EpisodeRow, {
  airDate,
  MissingEpisodeRow,
  withMissing,
  withMissingSeasons,
} from "./EpisodeRow";

type ItemSummary = components["schemas"]["ItemSummary"];

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
});

const base: ItemSummary = {
  id: 42,
  libraryId: 1,
  kind: "episode",
  parentId: 7,
  title: "Good News About Hell",
  year: null,
  idx: 1,
  parentIdx: 1,
  rating: 8.24,
  durationMs: 57 * 60_000,
  addedAt: 0,
  posterId: null,
  posterHash: null,
  posterBlurhash: null,
  backdropId: 9,
  viewOffsetMs: 0,
  viewCount: 0,
};

it("shows the still, number, air date, runtime, ratings and overview", () => {
  const onPlay = vi.fn();
  dispose = render(
    () => (
      <EpisodeRow
        episode={{
          ...base,
          thumbId: 5,
          summary: "Mark leads a team.",
          airDate: "2022-02-18",
          myRating: 7,
          viewOffsetMs: 57 * 30_000,
        }}
        onPlay={onPlay}
      />
    ),
    document.body,
  );
  expect(document.querySelector("img")?.getAttribute("src")).toBe("/api/v1/images/5?w=480");
  expect(document.querySelector(".mbl-episode-row-title")?.textContent).toBe(
    "1. Good News About Hell",
  );
  const facts = document.querySelector(".mbl-episode-row-facts")?.textContent ?? "";
  expect(facts).toContain(airDate("2022-02-18", "en"));
  expect(facts).toContain("57 min");
  expect(facts).toContain("★ 8.2");
  expect(facts).toContain("♥ 3.5/5");
  expect(document.querySelector(".mbl-episode-row-summary")?.textContent).toBe(
    "Mark leads a team.",
  );
  expect(
    (document.querySelector(".mbl-episode-row-progress > span") as HTMLElement).style.width,
  ).toBe("50%");
  document.querySelector("button")?.click();
  expect(onPlay).toHaveBeenCalledOnce();
});

it("falls back from the still to a frame and then the show's backdrop", () => {
  dispose = render(
    () => <EpisodeRow episode={{ ...base, viewCount: 1 }} onPlay={() => {}} />,
    document.body,
  );
  const img = () => document.querySelector("img") as HTMLImageElement;
  // No still: a picture from the video (10 % in, at most 5 minutes).
  expect(img().getAttribute("src")).toBe("/api/v1/items/42/snapshot?at=300000");
  img().dispatchEvent(new Event("error"));
  expect(img().getAttribute("src")).toBe("/api/v1/images/9?w=480");
  img().dispatchEvent(new Event("error"));
  expect(document.querySelector("img")).toBeNull();
  expect(document.querySelector(".mbl-episode-row-watched")).not.toBeNull();
});

it("formats air dates and keeps text it cannot read", () => {
  expect(airDate("2022-02-18", "en")).toMatch(/2022/);
  expect(airDate("sometime", "en")).toBe("sometime");
});

it("puts missing episodes in by number, or last when some episodes have no number", () => {
  const items = [1, 2, 5].map((idx) => ({ ...base, id: 100 + idx, idx }));
  const missing = [
    { episode: 4, title: "Four" },
    { episode: 3, title: "Three" },
  ];
  const order = withMissing(items, missing).map((e) =>
    e.kind === "have" ? `have ${e.item.idx}` : `missing ${e.episode.episode}`,
  );
  expect(order).toEqual(["have 1", "have 2", "missing 3", "missing 4", "have 5"]);

  const unnumbered = [...items, { ...base, id: 200, idx: null }];
  const last = withMissing(unnumbered, missing).map((e) => e.kind);
  expect(last).toEqual(["have", "have", "have", "have", "missing", "missing"]);
  expect(withMissing(items, [])).toHaveLength(3);
});

it("draws a missing episode greyed out with its title, date and overview but no play button", () => {
  dispose = render(
    () => (
      <MissingEpisodeRow
        episode={{
          episode: 3,
          title: "Half Loop",
          airDate: "2022-02-25",
          summary: "Mark takes a trip.",
        }}
      />
    ),
    document.body,
  );
  const row = document.querySelector('[data-testid="missing-episode-row"]') as HTMLElement;
  expect(row.textContent).toContain("3.");
  expect(row.textContent).toContain("Half Loop");
  expect(row.textContent).toContain("Missing");
  expect(row.textContent).toContain("2022");
  expect(row.textContent).toContain("Mark takes a trip.");
  expect(row.querySelector("button")).toBeNull();
  expect(row.querySelector("a")).toBeNull();
});

it("puts wholly missing seasons among the show's seasons by number", () => {
  const seasons = [2, 4].map((idx) => ({ ...base, id: 300 + idx, kind: "season" as const, idx }));
  const missing = [3, 1].map((season) => ({ season, whole: true, episodes: [] }));
  const order = withMissingSeasons(seasons, missing).map((e) =>
    e.kind === "missingSeason"
      ? `missing ${e.season.season}`
      : e.kind === "have"
        ? `have ${e.item.idx}`
        : "",
  );
  expect(order).toEqual(["missing 1", "have 2", "missing 3", "have 4"]);
});
