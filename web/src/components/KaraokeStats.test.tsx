import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { byRoom, type HistorySong, KaraokeHistory, KaraokeTop } from "./KaraokeStats";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
const playItem = vi.fn();
vi.mock("../context/PlayerContext", () => ({ usePlayer: () => ({ playItem }) }));

// Made-up songs and singers.
const song = (id: number, room: string, startedAt: number, extra: Partial<HistorySong> = {}) =>
  ({
    id,
    room,
    roomStartedAtMs: startedAt,
    title: `Tune ${id}`,
    sungAtMs: startedAt + id,
    singers: [
      { name: "Anna", score: 4000, mine: true },
      { name: "TV", score: 0, mine: false },
    ],
    ...extra,
  }) as HistorySong;

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  playItem.mockReset();
});
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const buttons = (root: ParentNode, text: string) =>
  [...root.querySelectorAll("button")].filter((b) => b.textContent === text);

it("splits the history by room and evening", () => {
  const evenings = byRoom([song(3, "ABCDE", 200), song(2, "ABCDE", 200), song(1, "ABCDE", 100)]);
  expect(evenings.map((e) => [e.room, e.startedAtMs, e.songs.length])).toEqual([
    ["ABCDE", 200, 2],
    ["ABCDE", 100, 1],
  ]);
});

it("shows what was sung and sings a song again", async () => {
  const get = vi.spyOn(client, "GET").mockResolvedValue({
    data: {
      songs: [
        song(2, "ABCDE", 100, { itemId: 7, teams: [{ id: 1, score: 3500, singers: 1 }] }),
        song(1, "ABCDE", 100, {
          songKey: "youtube:abcdefghijk",
          url: "https://www.youtube.com/watch?v=abcdefghijk",
        }),
      ],
      next: 1,
    },
  } as never);
  const onSingVideo = vi.fn();
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <KaraokeHistory onSingVideo={onSingVideo} />, root);
  await flush();
  expect(root.textContent).toContain("Tune 2");
  expect(root.textContent).toContain("Anna 4000");
  expect(root.textContent).toContain("Blue team 3500");
  expect(root.textContent).not.toContain("TV 0");
  const sing = buttons(root, "Sing");
  sing[0].click();
  expect(playItem).toHaveBeenCalledWith({ itemId: 7, title: "Tune 2", karaoke: true });
  sing[1].click();
  expect(onSingVideo).toHaveBeenCalledWith("https://www.youtube.com/watch?v=abcdefghijk", "Tune 1");
  buttons(root, "Show more")[0].click();
  await flush();
  expect(get).toHaveBeenLastCalledWith("/api/v1/karaoke/history", {
    params: { query: { before: 1 } },
  });
});

it("shows the top lists for the chosen period", async () => {
  const get = vi.spyOn(client, "GET").mockImplementation(((
    _path: string,
    init: { params: { query: { period: string } } },
  ) =>
    Promise.resolve({
      data: {
        period: init.params.query.period,
        singers: [{ name: "Anna", mine: true, songs: 2, best: 5000, average: 4500 }],
        songs: [{ itemId: 7, title: "Nobody – Tune", times: 3, best: 5000, lastSungAtMs: 1 }],
        mine: [],
      },
    })) as never);
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <KaraokeTop onSingVideo={vi.fn()} />, root);
  await flush();
  expect(get).toHaveBeenCalledWith("/api/v1/karaoke/top", {
    params: { query: { period: "month" } },
  });
  expect(root.textContent).toContain("Anna");
  expect(root.textContent).toContain("Average 4500");
  expect(root.textContent).toContain("Nobody – Tune");
  buttons(root, "Sing")[0].click();
  expect(playItem).toHaveBeenCalledWith({ itemId: 7, title: "Nobody – Tune", karaoke: true });
  buttons(root, "This week")[0].click();
  await flush();
  expect(get).toHaveBeenLastCalledWith("/api/v1/karaoke/top", {
    params: { query: { period: "week" } },
  });
});
