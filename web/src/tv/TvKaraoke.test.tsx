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

beforeEach(() => {
  songs = [track(1), clip];
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    const data: Record<string, unknown> = {
      "/api/v1/karaoke/book": { songs, sweeping: false },
      "/api/v1/karaoke/lists": [{ id: 7, name: "Party", songs: 1 }],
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
