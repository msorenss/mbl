import { render } from "solid-js/web";
import { afterEach, expect, it } from "vitest";
import { formatRating, safeRatingUrl } from "../utils/ratings";
import RatingsRow from "./RatingsRow";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
});

it("formats each scale and links only to https pages", () => {
  expect(formatRating({ source: "imdb", value: 8.25, max: 10 })).toBe("8.3");
  expect(formatRating({ source: "rt_critics", value: 87, max: 100 })).toBe("87%");
  expect(formatRating({ source: "letterboxd", value: 4, max: 5 })).toBe("4.0/5");
  expect(safeRatingUrl("https://www.imdb.com/title/tt1/")).toBe("https://www.imdb.com/title/tt1/");
  expect(safeRatingUrl("javascript:alert(1)")).toBeUndefined();
  expect(safeRatingUrl("http://example.com")).toBeUndefined();
});

it("shows the ratings in the order given, with links and votes", () => {
  dispose = render(
    () => (
      <RatingsRow
        ratings={[
          {
            source: "rt_critics",
            value: 87,
            max: 100,
            url: "https://www.rottentomatoes.com/m/heat",
          },
          { source: "imdb", value: 8.3, max: 10, votes: 700000 },
          { source: "nfo:kinopoisk", value: 8, max: 10 },
        ]}
      />
    ),
    document.body,
  );
  const items = [...document.querySelectorAll("li")];
  expect(items.map((li) => li.textContent)).toEqual([
    "Rotten Tomatoes 87%",
    "IMDb 8.3",
    "kinopoisk 8.0",
  ]);
  expect(items[0].querySelector("a")?.getAttribute("rel")).toBe("noopener noreferrer");
  expect(items[1].querySelector("a")).toBeNull();
  expect(items[1].title).toContain("votes");
});

it("shows nothing without ratings", () => {
  dispose = render(() => <RatingsRow ratings={[]} />, document.body);
  expect(document.querySelector("ul")).toBeNull();
});
