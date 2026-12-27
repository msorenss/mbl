import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { forgetRoomWish, takeRoomWish } from "../utils/karaokeRoom";
import TvKaraoke, { PAGE } from "./TvKaraoke";

type Params = Record<string, string | undefined>;
const mocks = vi.hoisted(() => ({
  playItem: vi.fn(),
  setParams: vi.fn(),
  screenReady: vi.fn(),
  params: {} as Record<string, string | undefined>,
}));
vi.mock("@solidjs/router", () => ({
  useSearchParams: () => [mocks.params, mocks.setParams],
}));
vi.mock("./TvShell", () => ({ useTv: () => ({ screenReady: mocks.screenReady }) }));
vi.mock("../context/PlayerContext", () => ({
  usePlayer: () => ({ playItem: mocks.playItem }),
  useOptionalPlayer: () => undefined,
}));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
vi.mock("../components/OnlinePlayer", () => ({
  OnlinePlayer: (props: { tv?: boolean; source: { title: string }; onClose: () => void }) => (
    <button type="button" data-testid="video" data-tv={props.tv} onClick={props.onClose}>
      {props.source.title}
    </button>
  ),
}));

const track = (id: number) => ({
  kind: "track",
  itemId: id,
  title: `Track ${id}`,
  artist: "Band",
  scores: 0,
});
const clip = {
  kind: "video",
  songKey: "youtube:abc",
  url: "https://example.org/v",
  title: "Clip",
  artist: "Singer",
  scores: 0,
};
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const key = (k: string) => document.querySelector<HTMLButtonElement>(`[data-tv-key="${k}"]`);
const titles = () => [...document.querySelectorAll(".tv-song .title")].map((e) => e.textContent);
let dispose: (() => void) | undefined;
let songs: unknown[];
let sources: unknown[];
let lists: unknown[];

beforeEach(() => {
  songs = [track(1), clip];
  sources = [];
  lists = [{ id: 7, name: "Party", songs: 1 }];
  localStorage.clear();
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    const data: Record<string, unknown> = {
      "/api/v1/karaoke/book": { songs, sweeping: false },
      "/api/v1/karaoke/search/sources": sources,
      "/api/v1/karaoke/search": {
        results: [{ source: "usdb", title: "Found", artist: "Nobody", backing: false }],
      },
      "/api/v1/karaoke/search/videos": [1, 2].map((n) => ({
        url: `https://example.org/${n}`,
        title: `Video ${n}`,
        songKey: `youtube:${n}`,
        fromUsdb: n === 1,
      })),
      "/api/v1/karaoke/lists": lists,
      "/api/v1/karaoke/lists/{id}": { id: 7, name: "Party", entries: [{ ...track(3), id: 1 }] },
    };
    return { data: data[path], response: new Response() };
  }) as never);
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  for (const m of [mocks.playItem, mocks.setParams, mocks.screenReady]) m.mockReset();
  forgetRoomWish();
});

async function open(start: Params = {}) {
  const [params, change] = createSignal<Params>(start);
  mocks.params = new Proxy({}, { get: (_, k) => params()[String(k)] });
  mocks.setParams.mockImplementation((next: Params) => change({ ...params(), ...next }));
  dispose = render(() => createComponent(TvKaraoke, {}), document.body);
  await tick();
}

it("lists library songs and videos and sings a library song in karaoke", async () => {
  await open();
  expect(titles()).toEqual(["Track 1", "Clip"]);
  expect(mocks.screenReady).toHaveBeenCalled();
  key("song-0")?.click();
  expect(mocks.playItem).toHaveBeenCalledWith(
    expect.objectContaining({ itemId: 1, karaoke: true }),
  );
  expect(takeRoomWish()).toBe(false);
});

it("plays a video over the page and goes back to its song", async () => {
  await open();
  key("song-1")?.click();
  const video = document.querySelector<HTMLButtonElement>('[data-testid="video"]');
  expect(video?.textContent).toBe("Singer – Clip");
  expect(video?.dataset.tv).toBe("true");
  // Replaced, so the remote's Back leaves the page afterwards instead of playing again.
  expect(mocks.setParams).toHaveBeenLastCalledWith(expect.anything(), { replace: true });
  video?.click();
  await tick();
  expect(document.querySelector('[data-testid="video"]')).toBeNull();
  expect(document.activeElement).toBe(key("song-1"));
});

it("opens a room with the next song", async () => {
  await open();
  key("room")?.click();
  expect(document.querySelector('[role="status"]')?.textContent).toContain("Choose the first song");
  key("song-0")?.click();
  expect(takeRoomWish()).toBe(true);
  expect(document.querySelector('[role="status"]')).toBeNull();
});

it("finds a song with the letters on the screen", async () => {
  await open();
  key("find")?.click();
  for (const k of ["C", "L", "I"]) key(`key-${k}`)?.click();
  expect(titles()).toEqual(["Clip"]);
  key("key-clear")?.click();
  expect(titles()).toHaveLength(2);
});

it("draws a long book a part at a time and moves on to the first new song", async () => {
  songs = Array.from({ length: PAGE + 5 }, (_, i) => track(i));
  await open();
  expect(titles()).toHaveLength(PAGE);
  key("song-more")?.click();
  await tick();
  expect(titles()).toHaveLength(PAGE + 5);
  expect(document.activeElement).toBe(key(`song-${PAGE}`));
  expect(key("song-more")).toBeNull();
});

it("opens a karaoke list and returns to it", async () => {
  await open({ list: "lists" });
  key("list-7")?.click();
  await tick();
  expect(titles()).toEqual(["Track 3"]);
  expect(document.activeElement).toBe(key("list-song-0"));
  mocks.setParams({ open: undefined });
  await tick();
  expect(document.activeElement).toBe(key("list-7"));
});

it("searches other places and lets the remote choose a found song's video", async () => {
  sources = [
    { id: "library", available: true },
    { id: "usdb", available: true },
  ];
  await open();
  key("find")?.click();
  key("source-usdb")?.click();
  key("key-F")?.click();
  key("key-search")?.click();
  await tick();
  expect(titles()).toEqual(["Found"]);
  key("usdb-0")?.click();
  await tick();
  await tick();
  // A step of its own: Back returns to the results.
  expect(mocks.setParams).toHaveBeenLastCalledWith({ videos: "1" });
  expect(titles()).toEqual(["Video 1", "Video 2"]);
  expect(document.activeElement).toBe(key("video-0"));
  mocks.setParams({ videos: undefined });
  await tick();
  expect(titles()).toEqual(["Found"]);
  expect(document.activeElement).toBe(key("usdb-0"));

  key("usdb-0")?.click();
  await tick();
  await tick();
  key("video-1")?.click();
  expect(document.querySelector('[data-testid="video"]')?.textContent).toBe("Video 2");
});

it("puts pressed songs in a list instead of singing them", async () => {
  const post = vi.spyOn(client, "POST").mockImplementation((async (
    _path: string,
    init: { params: { path: { id: number } } },
  ) => ({
    data: { id: init.params.path.id, name: "Party", songs: 2 },
    response: new Response(),
  })) as never);
  await open();
  key("add")?.click();
  await tick();
  expect(key("add-7")?.getAttribute("aria-pressed")).toBe("true");
  key("song-0")?.click();
  key("song-1")?.click();
  await tick();
  await tick();
  const songs = "/api/v1/karaoke/lists/{id}/songs";
  const params = { path: { id: 7 } };
  expect(post.mock.calls).toEqual([
    [songs, { params, body: { itemId: 1 } }],
    [songs, { params, body: { songKey: "youtube:abc" } }],
  ]);
  expect(document.querySelector('[role="status"]')?.textContent).toBe("Added Clip to Party.");
  expect(mocks.playItem).not.toHaveBeenCalled();
  // Off again: OK sings.
  key("add")?.click();
  key("song-0")?.click();
  expect(mocks.playItem).toHaveBeenCalled();
});

it("makes one new list for two songs pressed quickly, a found song with its own name", async () => {
  sources = [
    { id: "library", available: true },
    { id: "usdb", available: true },
  ];
  lists = [];
  const post = vi.spyOn(client, "POST").mockImplementation((async () => {
    lists = [{ id: 9, name: "My karaoke songs", songs: 1 }];
    return { data: lists[0], response: new Response() };
  }) as never);
  await open();
  key("add")?.click();
  await tick();
  expect(key("add-new")?.getAttribute("aria-pressed")).toBe("true");
  key("find")?.click();
  key("source-usdb")?.click();
  key("key-F")?.click();
  key("key-search")?.click();
  await tick();
  key("usdb-0")?.click();
  await tick();
  key("video-0")?.click();
  key("video-1")?.click();
  for (let i = 0; i < 5; i++) await tick();
  const song = (n: number) => ({ songKey: `youtube:${n}`, title: "Found", artist: "Nobody" });
  expect(post.mock.calls.map((c) => c[0])).toEqual([
    "/api/v1/karaoke/lists",
    "/api/v1/karaoke/lists/{id}/songs",
    "/api/v1/karaoke/lists/{id}/songs",
  ]);
  expect(post.mock.calls.slice(1).map((c) => (c[1] as { body: unknown }).body)).toEqual([
    song(1),
    song(2),
  ]);
  expect(key("add-9")?.getAttribute("aria-pressed")).toBe("true");
});

it("says why a song could not be added", async () => {
  vi.spyOn(client, "POST").mockResolvedValue({ error: {}, response: new Response() } as never);
  await open();
  key("add")?.click();
  await tick();
  key("song-0")?.click();
  await tick();
  expect(document.querySelector('[role="status"]')?.textContent).toBe("Could not add the song.");
});
