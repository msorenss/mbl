import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { components } from "../api/schema";
import { nextPlayable, OnlineSeries, playableSource } from "./OnlineSeries";

type Season = components["schemas"]["OnlineSeason"];

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const source = (url: string, restriction: string | null = null) => ({
  provider: "se.example.site",
  providerName: "Example site",
  url,
  streamUrl: null,
  restriction,
});

const season: Season = {
  tmdbId: 100,
  title: "Singles Inferno",
  originalTitle: "솔로지옥",
  season: 1,
  seasons: [1, 2],
  poster: null,
  checkedAt: 1,
  providers: [
    { id: "se.example.site", name: "Example site", pages: 1, episodes: 2, error: null },
    { id: "mbl.generic-web", name: "Web search", pages: 0, episodes: 0, error: "timed out" },
  ],
  watchOn: [
    { name: "Netflix", logo: null, kind: "flatrate" },
    { name: "SVT Play", logo: null, kind: "free" },
  ],
  watchRegion: "SE",
  watchLink: "https://www.themoviedb.org/tv/100/watch?locale=SE",
  episodes: [
    { number: 1, title: "One", airDate: null, still: null, sources: [source("https://s/1")] },
    {
      number: 2,
      title: "Two",
      airDate: null,
      still: null,
      sources: [source("https://s/2", "sign-in")],
    },
    { number: 3, title: "Three", airDate: null, still: null, sources: [] },
    { number: 4, title: "Four", airDate: null, still: null, sources: [source("https://s/4")] },
  ],
};

it("plays only sources without a restriction and skips to the next playable episode", () => {
  expect(playableSource(season.episodes[0])?.url).toBe("https://s/1");
  expect(playableSource(season.episodes[1])).toBeUndefined();
  expect(nextPlayable(season, 1)?.number).toBe(4);
  expect(nextPlayable(season, 4)).toBeUndefined();
});

it("searches by series, lists a season and explains where it looked", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/online/series")
      return {
        data: [
          {
            tmdbId: 100,
            title: "Singles Inferno",
            originalTitle: "솔로지옥",
            year: 2021,
            overview: null,
            poster: null,
            originCountry: ["KR"],
          },
        ],
      };
    return { data: season };
  }) as never);
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => createComponent(OnlineSeries, {}), root);

  const input = root.querySelector<HTMLInputElement>("input[type=search]") as HTMLInputElement;
  input.value = "singles";
  input.dispatchEvent(new Event("input", { bubbles: true }));
  root
    .querySelector("form")
    ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  await tick();
  await tick();
  const hit = [...root.querySelectorAll("button")].find((b) =>
    b.textContent?.includes("Singles Inferno"),
  );
  expect(hit?.textContent).toContain("KR");
  hit?.click();
  await tick();
  await tick();

  expect(root.textContent).toContain("Sources found for 3 of 4 episodes.");
  const rows = [...root.querySelectorAll("li.mbl-card")];
  expect(rows).toHaveLength(4);
  expect(rows[0].textContent).toContain("Play");
  expect(rows[1].querySelector("a")?.getAttribute("href")).toBe("https://s/2");
  expect(rows[2].textContent).toContain("Missing");
  expect(root.textContent).toContain("Web search: timed out");
  expect(root.textContent).toContain("Example site: 1 pages, 2 episodes");
  expect(root.textContent).toContain("Available on (SE):");
  expect(root.textContent).toContain("SVT Play (free)");
  const where = [...root.querySelectorAll("a")].find((a) =>
    a.textContent?.includes("Where to watch"),
  );
  expect(where?.getAttribute("href")).toBe("https://www.themoviedb.org/tv/100/watch?locale=SE");
});
