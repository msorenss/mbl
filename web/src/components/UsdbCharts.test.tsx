import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { type ChartSong, UsdbCharts } from "./UsdbCharts";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
const playItem = vi.fn();
vi.mock("../context/PlayerContext", () => ({ usePlayer: () => ({ playItem }) }));

// Made-up songs.
const owned: ChartSong = {
  id: 123,
  artist: "Nobody",
  title: "Made Up",
  language: "English",
  year: "1999",
  edition: "SingStar",
  golden: true,
  views: 42,
  rating: 7,
  trackId: 7,
  trackNotes: { source: "usdb", usdbId: 123 },
  trackHasThis: true,
  videoHasThis: false,
};
const bare: ChartSong = {
  id: 8,
  artist: "Someone",
  title: "Other",
  golden: false,
  views: 5,
  trackId: 9,
  trackHasThis: false,
  videoHasThis: false,
};
const away: ChartSong = {
  id: 9,
  artist: "Far",
  title: "Away",
  golden: false,
  views: 1,
  trackHasThis: false,
  videoHasThis: false,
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
const rows = () => [...document.querySelectorAll("section > ol > li")];
const button = (row: Element, text: string) =>
  [...row.querySelectorAll("button")].find((b) => b.textContent === text) as
    | HTMLButtonElement
    | undefined;

function mockGet(chart: { songs: ChartSong[]; more: boolean }, videos: string[] = []) {
  return vi.spyOn(client, "GET").mockImplementation(((path: string) => {
    if (path === "/api/v1/system/usdb")
      return Promise.resolve({
        data: { configured: true, user: "u", password: "<set>", automatic: false },
      });
    if (path === "/api/v1/karaoke/usdb/chart")
      return Promise.resolve({ data: { ...chart, start: 0 } });
    return Promise.resolve({ data: videos });
  }) as never);
}

it("shows USDB's list with what MBL has and acts on each song", async () => {
  const get = mockGet({ songs: [owned, bare, away], more: false }, ["abcdefghijk"]);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ data: { file: "a.txt", notes: 4, voices: 1 } } as never);
  const onSingVideo = vi.fn();
  dispose = render(() => <UsdbCharts onSingVideo={onSingVideo} />, document.body);
  await flush();
  await flush();
  expect(rows()).toHaveLength(3);
  const badges = [...rows()[0].querySelectorAll("li")].map((li) => li.textContent);
  expect(badges).toEqual(["USDB", "In your library", "Golden notes", "★ 3.5", "42 views"]);

  button(rows()[0], "Sing")?.click();
  expect(playItem).toHaveBeenCalledWith({
    itemId: 7,
    title: "Made Up",
    subtitle: "Nobody",
    karaoke: true,
  });

  button(rows()[1], "Use this file")?.click();
  await flush();
  expect(post).toHaveBeenCalledWith("/api/v1/items/{id}/karaoke/usdb", {
    params: { path: { id: 9 } },
    body: { songId: 8 },
  });
  expect(button(rows()[1], "Sing")).toBeTruthy();

  button(rows()[2], "Find video")?.click();
  await flush();
  button(rows()[2], "Play video")?.click();
  expect(onSingVideo).toHaveBeenCalledWith(
    "https://www.youtube.com/watch?v=abcdefghijk",
    "Far – Away",
    expect.objectContaining({ id: expect.any(Number) }),
  );
  expect(get).toHaveBeenCalledWith("/api/v1/karaoke/usdb/chart", {
    params: { query: { order: "views", language: undefined, edition: undefined, start: 0 } },
  });
});

it("says where to add a USDB account when there is none", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { configured: false, user: "", password: "", automatic: false },
  } as never);
  dispose = render(() => <UsdbCharts onSingVideo={vi.fn()} />, document.body);
  await flush();
  expect(document.body.textContent).toContain("Add your USDB account");
});
