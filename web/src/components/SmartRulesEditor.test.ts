import { expect, it } from "vitest";
import { continueHref } from "./OnlineSeriesRow";
import { parseRules, rulesJson, splitList } from "./SmartRulesEditor";

it("stores only the rules that are set", () => {
  expect(splitList(" Drama, Comedy,,drama , Drama")).toEqual(["Drama", "Comedy", "drama"]);
  const json = rulesJson({ genres: ["Drama"], kinds: [], yearFrom: undefined, titleContains: "" });
  expect(JSON.parse(json)).toEqual({ genres: ["Drama"] });
  expect(parseRules(json)).toEqual({ genres: ["Drama"] });
  expect(parseRules("not json")).toEqual({});
  expect(parseRules(null)).toEqual({});
});

it("opens a recent online show at its season in WebTV", () => {
  const href = continueHref({
    tmdbId: 42,
    title: "Singles & Co",
    poster: null,
    season: 2,
    episode: 5,
    updatedAt: 0,
  });
  const url = new URL(href, "https://mbl.example");
  expect(url.pathname).toBe("/webtv");
  expect(Object.fromEntries(url.searchParams)).toEqual({
    tmdb: "42",
    season: "2",
    episode: "5",
    title: "Singles & Co",
  });
});
