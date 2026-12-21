import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { type BookSong, KaraokeBook, matches } from "./KaraokeBook";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
const playItem = vi.fn();
vi.mock("../context/PlayerContext", () => ({ usePlayer: () => ({ playItem }) }));

const track: BookSong = {
  kind: "track",
  itemId: 7,
  title: "Made Up",
  artist: "Nobody",
  album: "Album",
  notes: { source: "folder", edition: "SingStar 80s" },
  lyrics: { source: "karaoke", synced: true },
  backing: false,
  scores: 3,
  bestScore: 8123,
};
const video: BookSong = {
  kind: "video",
  songKey: "youtube:Sj_9CiNkkn4",
  url: "https://www.youtube.com/watch?v=Sj_9CiNkkn4",
  title: "Waterloo",
  artist: "ABBA",
  lyrics: { source: "lrclib", synced: true },
  backing: true,
  scores: 0,
};

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  playItem.mockReset();
});
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const rows = () => [...document.querySelectorAll("section > ul > li")];
const button = (row: Element, text: string) =>
  [...row.querySelectorAll("button")].find((b) => b.textContent === text) as HTMLButtonElement;

it("finds songs by every word of the search, the edition included", () => {
  expect(matches(track, "nobody made")).toBe(true);
  expect(matches(track, "singstar")).toBe(true);
  expect(matches(track, "abba")).toBe(false);
  expect(matches(video, "")).toBe(true);
});

it("lists the songs with where their notes come from and sings them", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { songs: [track, video], sweeping: false },
    response: new Response(),
  } as never);
  const onSingVideo = vi.fn();
  dispose = render(() => <KaraokeBook onSingVideo={onSingVideo} />, document.body);
  await flush();
  expect(rows()).toHaveLength(2);
  const badges = [...rows()[0].querySelectorAll("li")].map((li) => li.textContent);
  expect(badges).toEqual(["From the folder", "SingStar 80s", "Synced lyrics", "Best score 8123"]);
  const videoBadges = [...rows()[1].querySelectorAll("li")].map((li) => li.textContent);
  expect(videoBadges).toEqual(["Synced lyrics", "Backing track"]);

  button(rows()[0], "Sing").click();
  expect(playItem).toHaveBeenCalledWith({
    itemId: 7,
    title: "Made Up",
    subtitle: "Nobody",
    karaoke: true,
  });
  button(rows()[1], "Sing").click();
  expect(onSingVideo).toHaveBeenCalledWith(
    "https://www.youtube.com/watch?v=Sj_9CiNkkn4",
    "ABBA – Waterloo",
  );

  // "With notes" leaves out the video, which only has lyrics and a backing track.
  const notes = [...document.querySelectorAll('[role="radio"]')].find(
    (el) => el.textContent === "With notes",
  ) as HTMLElement;
  notes.click();
  expect(rows().map((r) => r.querySelector("div div")?.textContent)).toEqual(["Made Up"]);
});

it("says when there is nothing to sing yet", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { songs: [], sweeping: false },
    response: new Response(),
  } as never);
  dispose = render(() => <KaraokeBook onSingVideo={() => {}} />, document.body);
  await flush();
  expect(document.body.textContent).toContain("Nothing to sing yet");
});
