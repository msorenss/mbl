import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import LyricsPanel, {
  activeLine,
  activeWord,
  lyricsViewMode,
  setLyricsViewMode,
  wordProgress,
} from "./LyricsPanel";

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
  setLyricsViewMode("inline");
  expect(lyricsViewMode()).toBe("inline");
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
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { itemId: 9, synced: true, source: "sidecar", lines: wordLines },
    response: new Response(),
  } as never);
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
  expect(document.querySelector('[aria-label="Intro"]')).not.toBeNull();
  expect(document.body.textContent).toContain("Hello world");

  setTime(1500);
  const activeWordSpan = document.querySelector('[data-word-active="true"]');
  expect(activeWordSpan?.textContent).toBe("Hello ");
  expect(document.querySelector('[aria-current="true"]')?.textContent).toBe("Hello world");
  expect(document.body.textContent).toContain("Next line");

  setTime(2500);
  expect(document.querySelector('[data-word-active="true"]')?.textContent).toBe("world");

  const exit = Array.from(document.querySelectorAll("button")).find((b) =>
    b.textContent?.includes("Exit karaoke"),
  );
  expect(exit).toBeDefined();
  exit?.click();
  expect(onExitKaraoke).toHaveBeenCalledTimes(1);
});
