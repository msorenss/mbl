import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { KaraokeRoom } from "../utils/karaokeRoom";
import { KaraokeLists } from "./KaraokeLists";
import { KaraokeSongPicker } from "./KaraokeSongPicker";
import { SongQueue, songName, songUrl } from "./player/KaraokeHost";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
const playItem = vi.fn();
vi.mock("../context/PlayerContext", () => ({
  usePlayer: () => ({ playItem }),
  useOptionalPlayer: () => ({ playItem }),
}));

// Made-up songs.
const detail = {
  id: 4,
  name: "Friday",
  songs: 2,
  updatedAtMs: 1,
  entries: [
    { id: 10, itemId: 7, title: "Made Up", artist: "Nobody" },
    {
      id: 11,
      songKey: "youtube:abcdefghijk",
      url: "https://www.youtube.com/watch?v=abcdefghijk",
      title: "Other",
    },
  ],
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
const button = (root: ParentNode, text: string) =>
  [...root.querySelectorAll("button")].find((b) => b.textContent === text) as HTMLButtonElement;

it("names and finds queued songs", () => {
  expect(songName({ title: "Made Up", artist: "Nobody" })).toBe("Nobody – Made Up");
  expect(songName({ title: "Other" })).toBe("Other");
  expect(songUrl({ songKey: "youtube:abcdefghijk" })).toBe(
    "https://www.youtube.com/watch?v=abcdefghijk",
  );
  expect(songUrl({})).toBeNull();
});

it("opens a list, sings its songs and moves them", async () => {
  vi.spyOn(client, "GET").mockImplementation(((path: string) =>
    Promise.resolve({
      data: path === "/api/v1/karaoke/lists" ? [{ ...detail, entries: undefined }] : detail,
    })) as never);
  const put = vi.spyOn(client, "PUT").mockResolvedValue({ data: detail } as never);
  const onSingVideo = vi.fn();
  dispose = render(() => <KaraokeLists onSingVideo={onSingVideo} />, document.body);
  await flush();
  expect(document.body.textContent).toContain("Friday");
  button(document.body, "Open").click();
  await flush();
  const rows = [...document.querySelectorAll("ol > li")];
  expect(rows).toHaveLength(2);
  button(rows[0], "Sing").click();
  expect(playItem).toHaveBeenCalledWith({
    itemId: 7,
    title: "Made Up",
    subtitle: "Nobody",
    karaoke: true,
  });
  button(rows[1], "Sing").click();
  expect(onSingVideo).toHaveBeenCalledWith("https://www.youtube.com/watch?v=abcdefghijk", "Other");
  (rows[1].querySelector('button[aria-label="Move up"]') as HTMLButtonElement).click();
  await flush();
  expect(put).toHaveBeenCalledWith("/api/v1/karaoke/lists/{id}/order", {
    params: { path: { id: 4 } },
    body: { songs: [11, 10] },
  });
});

const room = {
  code: "ABCDE",
  title: "Song",
  clock: { itemId: 7, positionMs: 0, playing: false, atMs: 0 },
  members: [],
  queue: [],
  guests: false,
  songs: [
    { id: 1, itemId: 7, title: "Made Up", artist: "Nobody", addedBy: "me", addedByName: "Anna" },
    { id: 2, itemId: 8, title: "Other", addedBy: "them", addedByName: "Bo" },
  ],
} as unknown as KaraokeRoom;

it("lets a member take off only their own songs, the host any", () => {
  const onRemove = vi.fn();
  dispose = render(() => <SongQueue room={room} me="me" onRemove={onRemove} />, document.body);
  let rows = [...document.querySelectorAll("li")];
  expect(rows.map((r) => r.querySelectorAll("button").length)).toEqual([1, 0]);
  (rows[0].querySelector("button") as HTMLButtonElement).click();
  expect(onRemove).toHaveBeenCalledWith(1);
  dispose();
  dispose = render(() => <SongQueue room={room} host />, document.body);
  rows = [...document.querySelectorAll("li")];
  // The second has "move up" too.
  expect(rows.map((r) => r.querySelectorAll("button").length)).toEqual([1, 2]);
});

it("adds a song from the song book and a whole list to the room", async () => {
  vi.spyOn(client, "GET").mockImplementation(((path: string) =>
    Promise.resolve({
      data:
        path === "/api/v1/karaoke/lists"
          ? [{ id: 4, name: "Friday", songs: 2, updatedAtMs: 1 }]
          : {
              songs: [
                {
                  kind: "video",
                  songKey: "youtube:abcdefghijk",
                  title: "Waterloo",
                  artist: "ABBA",
                  backing: false,
                  scores: 0,
                },
              ],
              sweeping: false,
            },
    })) as never);
  const send = vi.fn();
  dispose = render(() => <KaraokeSongPicker room={room} me="me" send={send} />, document.body);
  await flush();
  button(document.body, "Add a song").click();
  await flush();
  await flush();
  const search = document.querySelector('input[type="search"]') as HTMLInputElement;
  search.value = "water";
  search.dispatchEvent(new Event("input", { bubbles: true }));
  await flush();
  await flush();
  button(document.body, "Add").click();
  expect(send).toHaveBeenCalledWith({ type: "addSong", songKey: "youtube:abcdefghijk" });
  const lists = document.querySelector(
    'select[aria-label="Add a karaoke list"]',
  ) as HTMLSelectElement;
  lists.value = "4";
  lists.dispatchEvent(new Event("change"));
  expect(send).toHaveBeenCalledWith({ type: "addList", listId: 4 });
});
