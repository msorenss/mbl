import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import {
  activeLine,
  activeWord,
  countdown,
  lineProgress,
  wordProgress,
} from "../utils/lyricsLines";
import LyricsPanel, { lyricsViewMode, setLyricsViewMode } from "./LyricsPanel";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  localStorage.clear();
  vi.restoreAllMocks();
});

const lines = [
  { startMs: 1000, text: "First" },
  { startMs: 5000, text: "Second" },
  { startMs: 9000, text: "Third" },
];

const wordLines = [
  {
    startMs: 1000,
    text: "Hello world",
    words: [
      { startMs: 1000, text: "Hello " },
      { startMs: 2000, text: "world" },
    ],
  },
  { startMs: 4000, text: "Next line" },
  { startMs: 7000, text: "Final line" },
];

it("finds the line and word being sung and computes progress", () => {
  expect(activeLine(lines, 0)).toBe(-1);
  expect(activeLine(lines, 1000)).toBe(0);
  expect(activeLine(lines, 7000)).toBe(1);
  expect(activeLine(lines, 60_000)).toBe(2);
  expect(activeLine([{ text: "unsynced" }], 5000)).toBe(-1);

  const words = wordLines[0].words!;
  expect(activeWord(words, 500)).toBe(-1);
  expect(activeWord(words, 1000)).toBe(0);
  expect(activeWord(words, 2100)).toBe(1);
  expect(wordProgress(words, 0, 1500, 4000)).toBeCloseTo(0.5);
  expect(wordProgress(words, 1, 3000, 4000)).toBeCloseTo(0.5);
  expect(wordProgress(words, 1, 4500, 4000)).toBe(1);
  expect(wordProgress(words, 1, 3250, null)).toBeCloseTo(0.5);
});

it("persists the lyrics view mode", () => {
  expect(lyricsViewMode()).toBe("inline");
  setLyricsViewMode("karaoke");
  expect(lyricsViewMode()).toBe("karaoke");
  setLyricsViewMode("off");
  expect(lyricsViewMode()).toBe("off");
  setLyricsViewMode("inline");
  expect(lyricsViewMode()).toBe("inline");
});

it("fills a line without word times over its sung length and counts in after a pause", () => {
  // "First" is 5 letters: sung for at least 1.5 s, never past the next line.
  expect(lineProgress("First", 1000, 1000, 5000)).toBe(0);
  expect(lineProgress("First", 1000, 1750, 5000)).toBeCloseTo(0.5);
  expect(lineProgress("First", 1000, 4000, 5000)).toBe(1);
  expect(lineProgress("A very long line that takes a while", 0, 1000, 2000)).toBe(0.5);

  const song = [
    { startMs: 6000, text: "In after the intro" },
    { startMs: 9000, text: "Right after" },
    { startMs: 20000, text: "After a break" },
  ];
  // Intro: 3, 2, 1 before the first line.
  expect(countdown(song, -1, 2000)).toBe(0);
  expect(countdown(song, -1, 3100)).toBe(3);
  expect(countdown(song, -1, 5500)).toBe(1);
  // No countdown when the next line follows straight on.
  expect(countdown(song, 0, 8000)).toBe(0);
  // "Right after" ends near 11 s; nine quiet seconds, then a count-in.
  expect(countdown(song, 1, 16000)).toBe(0);
  expect(countdown(song, 1, 18200)).toBe(2);
  expect(countdown(song, 2, 25000)).toBe(0);
});

it("shows nothing when lyrics are hidden but still reports that there are some", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { itemId: 9, synced: true, source: "sidecar", lines },
    response: new Response(),
  } as never);
  const onAvailability = vi.fn();
  dispose = render(
    () => createComponent(LyricsPanel, { itemId: 9, mode: "off", timeMs: 1200, onAvailability }),
    document.body,
  );
  await tick();
  expect(document.querySelector('[aria-label="Lyrics"]')).toBeNull();
  expect(onAvailability).toHaveBeenLastCalledWith(true);
});

it("highlights synced lyrics, seeks on click, and hides when there are none", async () => {
  const get = vi.spyOn(client, "GET").mockResolvedValue({
    data: { itemId: 4, synced: true, source: "sidecar", lines },
    response: new Response(),
  } as never);
  const onSeek = vi.fn();
  const onAvailability = vi.fn();
  const [time, setTime] = createSignal(0);
  dispose = render(
    () =>
      createComponent(LyricsPanel, {
        itemId: 4,
        get timeMs() {
          return time();
        },
        onSeek,
        onAvailability,
      }),
    document.body,
  );
  await tick();
  expect(get).toHaveBeenCalledWith("/api/v1/items/{id}/lyrics", { params: { path: { id: 4 } } });
  expect(onAvailability).toHaveBeenLastCalledWith(true);
  expect(document.body.textContent).toContain("Second");
  expect(document.querySelector('[aria-current="true"]')).toBeNull();
  setTime(5500);
  expect(document.querySelector('[aria-current="true"]')?.textContent).toBe("Second");

  const buttons = Array.from(document.querySelectorAll("button"));
  buttons[2].click();
  expect(onSeek).toHaveBeenCalledWith(9);

  dispose?.();
  document.body.innerHTML = "";
  get.mockResolvedValue({ error: {}, response: new Response(null, { status: 404 }) } as never);
  dispose = render(
    () => createComponent(LyricsPanel, { itemId: 5, timeMs: 0, onAvailability }),
    document.body,
  );
  await tick();
  expect(document.querySelector('[aria-label="Lyrics"]')).toBeNull();
  expect(onAvailability).toHaveBeenLastCalledWith(false);
});

it("renders karaoke stage with waiting dots, word highlighting, and exit", async () => {
  // No notes: the server answers 404, and the words are there without them.
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data: path.endsWith("/lyrics")
      ? { itemId: 9, synced: true, source: "sidecar", lines: wordLines }
      : undefined,
    response: new Response(),
  })) as never);
  const onExitKaraoke = vi.fn();
  const [time, setTime] = createSignal(200);
  dispose = render(
    () =>
      createComponent(LyricsPanel, {
        itemId: 9,
        mode: "karaoke",
        get timeMs() {
          return time();
        },
        onExitKaraoke,
      }),
    document.body,
  );
  await tick();
  expect(document.querySelector('[data-lyrics-mode="karaoke"]')).not.toBeNull();
  expect(document.querySelector(".mbl-karaoke-intro")).not.toBeNull();
  // A one-second intro is too short to count in: plain waiting dots.
  expect(document.querySelector(".mbl-karaoke-intro")?.getAttribute("data-countdown")).toBe("0");
  expect(document.body.textContent).toContain("Hello world");

  setTime(1500);
  const activeWordSpan = document.querySelector('[data-word-active="true"]');
  expect(activeWordSpan?.textContent).toBe("Hello ");
  expect(document.querySelector('[aria-current="true"]')?.textContent).toBe("Hello world");
  expect(document.body.textContent).toContain("Next line");

  setTime(2500);
  expect(document.querySelector('[data-word-active="true"]')?.textContent).toBe("world");

  // "Next line" has no word times: the whole line fills as it is sung.
  setTime(4500);
  expect(
    document
      .querySelector('[aria-current="true"] [data-line-fill]')
      ?.getAttribute("data-line-fill"),
  ).toBe("31");

  const exit = Array.from(document.querySelectorAll("button")).find((b) =>
    b.textContent?.includes("Exit karaoke"),
  );
  expect(exit).toBeDefined();
  exit?.click();
  expect(onExitKaraoke).toHaveBeenCalledTimes(1);
});

it("marks notes made by MBL and tells the player about them", async () => {
  const voices = [{ lines: [] }];
  const notes = { itemId: 9, minPitch: 0, maxPitch: 1, voices, madeWithAi: true, noPoints: false };
  const get = vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data: path.endsWith("/lyrics")
      ? { itemId: 9, synced: true, source: "sidecar", lines: wordLines }
      : { ...notes },
    response: new Response(),
  })) as never);
  const onMadeFile = vi.fn();
  const onNotes = vi.fn();
  const [revision, setRevision] = createSignal(0);
  const [mode, setMode] = createSignal<"inline" | "karaoke">("inline");
  dispose = render(
    () =>
      createComponent(LyricsPanel, {
        itemId: 9,
        timeMs: 0,
        get mode() {
          return mode();
        },
        get revision() {
          return revision();
        },
        onMadeFile,
        onNotes,
      }),
    document.body,
  );
  await tick();
  expect(get).toHaveBeenCalledTimes(1);
  expect(onMadeFile).toHaveBeenLastCalledWith(null);
  setMode("karaoke");
  await tick();
  expect(document.querySelector('[data-testid="made-with-ai"]')).not.toBeNull();
  expect(onMadeFile).toHaveBeenLastCalledWith("made");
  expect(document.body.textContent).toContain("Sing for points");
  expect(onNotes).toHaveBeenLastCalledWith(notes);

  // Without points the notes are only shown, and no singer scores with them.
  notes.noPoints = true;
  setRevision(1);
  await tick();
  await tick();
  expect(document.querySelector(".mbl-karaoke-notes")).not.toBeNull();
  expect(document.body.textContent).not.toContain("Sing for points");
  expect(onNotes).toHaveBeenLastCalledWith(null);
});

it("hands over the notes of this song only, never the last one's", async () => {
  const notes = { minPitch: 0, maxPitch: 1, voices: [] };
  vi.spyOn(client, "GET").mockImplementation((async (
    path: string,
    init: { params: { path: { id: number } } },
  ) => {
    if (path.endsWith("/lyrics")) {
      const source = init.params.path.id === 1 ? "ultraStar" : "sidecar";
      return { data: { source, synced: true, lines } };
    }
    return { data: notes };
  }) as never);
  const told: unknown[] = [];
  const [id, setId] = createSignal(1);
  dispose = render(
    () =>
      createComponent(LyricsPanel, {
        get itemId() {
          return id();
        },
        positionMs: () => 0,
        wantNotes: true,
        onNotes: (song: unknown) => told.push(song),
      } as never),
    document.body.appendChild(document.createElement("div")),
  );
  for (let n = 0; n < 5; n++) await tick();
  expect(told.at(-1)).toEqual(notes);
  setId(2);
  for (let n = 0; n < 5; n++) await tick();
  expect(told.at(-1)).toBeNull();
});
