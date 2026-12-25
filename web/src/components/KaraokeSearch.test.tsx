import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { KaraokeHit } from "../utils/karaokeSearch";
import { clock, KaraokeSearch } from "./KaraokeSearch";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
const playItem = vi.fn();
vi.mock("../context/PlayerContext", () => ({ usePlayer: () => ({ playItem }) }));
vi.mock("./KaraokeBook", () => ({
  KaraokeBook: (props: { query?: string }) => <div data-testid="book">{props.query}</div>,
}));

// Made-up songs.
const track: KaraokeHit = { source: "library", title: "Mine", itemId: 7, backing: false };
const onUsdb: KaraokeHit = {
  source: "usdb",
  title: "Made Up",
  artist: "Nobody",
  usdb: { id: 9, artist: "Nobody", title: "Made Up", edition: "Pack", golden: true, views: 1 },
  backing: false,
};
const clip: KaraokeHit = {
  source: "youtube",
  title: "Nobody - Made Up (Official)",
  url: "https://www.youtube.com/watch?v=AAAAAAAAAAA",
  durationMs: 169_000,
  backing: false,
};
const video = (n: number, fromUsdb = false) => ({
  url: `https://www.youtube.com/watch?v=BBBBBBBBBB${n}`,
  title: `Video ${n}`,
  songKey: `youtube:BBBBBBBBBB${n}`,
  fromUsdb,
});

let dispose: (() => void) | undefined;
let answers: Record<string, () => Promise<unknown>>;
let videos: unknown[];
let sources: unknown[];
let get: ReturnType<typeof vi.spyOn>;
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const answer = (results: unknown[], warning?: unknown) => () =>
  Promise.resolve({ data: { results, warning } });

beforeEach(() => {
  localStorage.clear();
  videos = [video(1, true), video(2)];
  sources = ["library", "usdb", "songs", "youtube"].map((id) => ({ id, available: true }));
  answers = {
    library: answer([track]),
    usdb: answer([onUsdb]),
    songs: answer([], { code: "timeout", message: "" }),
    youtube: answer([clip]),
  };
  get = vi.spyOn(client, "GET").mockImplementation(((
    path: string,
    options: { params: { query: { source: string } } },
  ) => {
    if (path === "/api/v1/karaoke/search/sources") return Promise.resolve({ data: sources });
    if (path === "/api/v1/karaoke/search/videos") return Promise.resolve({ data: videos });
    if (path === "/api/v1/karaoke/search") return answers[options.params.query.source]();
    if (path === "/api/v1/karaoke/lists")
      return Promise.resolve({ data: [{ id: 5, name: "Friday", songs: 0, updatedAtMs: 1 }] });
    return Promise.resolve({ data: { configured: true, automatic: false } });
  }) as never);
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  playItem.mockReset();
});

const button = (name: string, within: ParentNode = document) =>
  [...within.querySelectorAll("button")].find((b) => b.textContent === name);
const group = (name: string) =>
  document.querySelector(`section[aria-label="${name}"]`) as HTMLElement | null;
const asked = () =>
  get.mock.calls
    .filter(([path]: unknown[]) => path === "/api/v1/karaoke/search")
    .map(
      ([, o]: unknown[]) => (o as { params: { query: { source: string } } }).params.query.source,
    );
async function open(admin = false) {
  const onSingVideo = vi.fn();
  dispose = render(() => <KaraokeSearch admin={admin} onSingVideo={onSingVideo} />, document.body);
  await flush();
  return onSingVideo;
}
async function searchFor(text: string) {
  const input = document.querySelector('input[type="search"]') as HTMLInputElement;
  input.value = text;
  input.dispatchEvent(new InputEvent("input", { bubbles: true }));
  document
    .querySelector("form")
    ?.dispatchEvent(new SubmitEvent("submit", { bubbles: true, cancelable: true }));
  await flush();
}

it("asks every open source and shows each when it answers", async () => {
  let late = (_: unknown) => {};
  answers.usdb = () =>
    new Promise((resolve) => {
      late = resolve;
    });
  sources[2] = { id: "songs", available: false, reason: { code: "notConfigured", message: "" } };
  await open();
  await searchFor(" made  up ");
  expect(asked()).toEqual(["library", "usdb", "youtube"]);
  expect(group("YouTube")?.textContent).toContain("Nobody - Made Up (Official)");
  expect(group("YouTube")?.textContent).toContain("2:49");
  expect(group("USDB")?.textContent).toContain("Searching…");
  expect(
    document.querySelector<HTMLElement>('[data-testid="book"]')?.parentElement?.style.display,
  ).toBe("none");
  late({ data: { results: [onUsdb] } });
  await flush();
  expect(group("USDB")?.textContent).toContain("Made Up");
  expect(group("USDB")?.textContent).toContain("Golden notes");

  // An empty field is the song book again.
  await searchFor("");
  expect(group("USDB")).toBeNull();
  expect(
    document.querySelector<HTMLElement>('[data-testid="book"]')?.parentElement?.style.display,
  ).toBe("");
});

it("filters the song book while typing and remembers where to search", async () => {
  await open();
  button("Song book")?.click();
  await searchFor("made");
  expect(asked()).toEqual([]);
  expect(document.querySelector('[data-testid="book"]')?.textContent).toBe("made");
  button("USDB")?.click();
  await searchFor("made");
  expect(asked()).toEqual(["usdb"]);
  // Another place is searched for the same words at once.
  button("YouTube")?.click();
  await flush();
  expect(asked()).toEqual(["usdb", "youtube"]);
  dispose?.();
  document.body.innerHTML = "";
  await open();
  expect(
    button("YouTube")?.getAttribute("aria-pressed") ??
      button("YouTube")?.getAttribute("aria-checked") ??
      button("YouTube")?.getAttribute("aria-selected"),
  ).toBe("true");
});

it("says why a source has nothing", async () => {
  await open();
  await searchFor("made");
  expect(group("Songs with lyrics")?.textContent).toContain("took too long");
  answers.youtube = () => Promise.reject(new Error("offline"));
  await searchFor("made");
  expect(group("YouTube")?.textContent).toContain("Could not search here right now.");
});

it("sings a track, a video, and a song whose video is chosen", async () => {
  const onSingVideo = await open();
  await searchFor("made");
  button("Sing", group("Song book") as HTMLElement)?.click();
  expect(playItem).toHaveBeenCalledWith(expect.objectContaining({ itemId: 7, karaoke: true }));
  button("Sing", group("YouTube") as HTMLElement)?.click();
  // Under the video's own title: which song it is, is not known.
  expect(onSingVideo).toHaveBeenLastCalledWith(clip.url, clip.title, undefined, undefined);

  button("Find video", group("USDB") as HTMLElement)?.click();
  await flush();
  const list = document.querySelector('ul[aria-label="Choose a video"]') as HTMLElement;
  expect(list.children).toHaveLength(2);
  expect(list.textContent).toContain("The video on USDB's page");
  list.querySelectorAll("button")[1].click();
  expect(onSingVideo).toHaveBeenLastCalledWith(video(2).url, "Video 2", undefined, {
    artist: "Nobody",
    title: "Made Up",
    usdbId: 9,
  });
});

it("plays the only video at once, offers admins the file, and says when there is none", async () => {
  videos = [video(1)];
  const onSingVideo = await open(true);
  await searchFor("made");
  button("Find video")?.click();
  await flush();
  expect(onSingVideo).toHaveBeenLastCalledWith(
    video(1).url,
    "Video 1",
    expect.objectContaining({ id: 9, name: "Nobody – Made Up" }),
    expect.objectContaining({ usdbId: 9 }),
  );
  videos = [];
  button("Find video")?.click();
  await flush();
  expect(group("USDB")?.textContent).toContain("Found no video of this song.");
});

it("puts any hit in a list, after its video is known", async () => {
  const post = vi
    .spyOn(client, "POST")
    .mockImplementation((() =>
      Promise.resolve({ data: { id: 5, name: "Friday", songs: 1, updatedAtMs: 1 } })) as never);
  const choose = async (within: ParentNode, nth = 0) => {
    const select = within.querySelectorAll<HTMLSelectElement>('select[aria-label="Add to list"]')[
      nth
    ];
    select.value = "5";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await flush();
  };
  const sent = () => (post.mock.calls.at(-1)?.[1] as { body?: unknown } | undefined)?.body;
  answers.youtube = answer([{ ...clip, songKey: "youtube:AAAAAAAAAAA" }]);
  await open();
  await searchFor("made");
  await choose(group("Song book") as HTMLElement);
  expect(sent()).toEqual({ itemId: 7 });
  await choose(group("YouTube") as HTMLElement);
  expect(sent()).toEqual({ songKey: "youtube:AAAAAAAAAAA", title: clip.title });

  // Several videos: nothing is added before one is chosen.
  await choose(group("USDB") as HTMLElement);
  expect(post).toHaveBeenCalledTimes(2);
  const list = document.querySelector('ul[aria-label="Choose a video"]') as HTMLElement;
  await choose(list, 1);
  expect(sent()).toEqual({ songKey: video(2).songKey, title: "Made Up", artist: "Nobody" });

  // The only one is taken at once.
  videos = [video(1)];
  await searchFor("made up");
  await choose(group("USDB") as HTMLElement);
  expect(sent()).toEqual({ songKey: video(1).songKey, title: "Made Up", artist: "Nobody" });
});

it("writes a length as minutes and seconds", () => {
  expect(clock(169_000)).toBe("2:49");
  expect(clock(undefined)).toBeUndefined();
});
