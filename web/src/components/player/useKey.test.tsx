import { createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import { keyText, useKey } from "./useKey";
import type { StemTarget } from "./useStems";

type Answer = (value: unknown) => void;
let asked: { semitones: number; track: string; path: string; answer: Answer }[];
let dispose: () => void;
let key: ReturnType<typeof useKey>;
let setTarget: (t: StemTarget | null) => void;
let setTrack: (t: "song" | "backing") => void;

beforeEach(() => {
  vi.useFakeTimers();
  asked = [];
  vi.spyOn(client, "POST").mockImplementation(
    ((path: string, init: { params: { query: { semitones: number; track: string } } }) =>
      new Promise((answer) => {
        asked.push({ ...init.params.query, path, answer });
      })) as never,
  );
  createRoot((d) => {
    dispose = d;
    const [target, changeTarget] = createSignal<StemTarget | null>(5);
    const [track, changeTrack] = createSignal<"song" | "backing">("song");
    setTarget = changeTarget;
    setTrack = changeTrack;
    key = useKey(target, track);
  });
});
afterEach(() => {
  dispose();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const answer = async (index: number, state: string) => {
  asked[index]?.answer({ data: { state } });
  await wait(0);
};

it("asks once for three quick presses and plays the last key when it is made", async () => {
  key.change(-1);
  key.change(-1);
  key.change(-1);
  expect([key.wanted(), key.playing(), key.making()]).toEqual([-3, 0, true]);
  await wait(400);
  expect(asked.map((a) => a.semitones)).toEqual([-3]);
  await answer(0, "making");
  expect(key.playing()).toBe(0);
  await wait(1000);
  await answer(1, "ready");
  expect([key.playing(), key.making()]).toEqual([-3, false]);
  expect(key.url()).toBe("/api/v1/items/5/karaoke/key/audio?semitones=-3&track=song");
});

it("plays only the last key when the answers come in another order", async () => {
  for (let i = 0; i < 3; i++) {
    key.change(-1);
    await wait(400);
  }
  expect(asked.map((a) => a.semitones)).toEqual([-1, -2, -3]);
  await answer(2, "ready");
  await answer(1, "ready");
  await answer(0, "ready");
  expect(key.playing()).toBe(-3);
  // Back up: the song goes on in −3 until −2 is there.
  key.change(1);
  expect([key.wanted(), key.playing()]).toEqual([-2, -3]);
  // And down again: it is what plays, so nobody is asked.
  key.change(-1);
  await wait(2000);
  expect(asked).toHaveLength(3);
  expect(key.making()).toBe(false);
});

it("starts the next song in its own key, whatever was on its way", async () => {
  key.change(1);
  await wait(400);
  setTarget("youtube:a b");
  expect([key.wanted(), key.making()]).toEqual([0, false]);
  await answer(0, "ready");
  await wait(2000);
  expect([key.playing(), key.url()]).toEqual([0, null]);
  expect(asked).toHaveLength(1);
  setTrack("backing");
  key.change(1);
  await wait(400);
  expect(asked[1]?.path).toBe("/api/v1/online/songs/{key}/karaoke/key");
  await answer(1, "ready");
  expect(key.url()).toBe(
    "/api/v1/online/songs/youtube%3Aa%20b/karaoke/key/audio?semitones=1&track=backing",
  );
  setTarget(null);
  expect(key.playing()).toBe(0);
});

it("keeps the earlier key and says so when a file cannot be made", async () => {
  key.change(1);
  await wait(400);
  await answer(0, "ready");
  key.change(1);
  await wait(400);
  await answer(1, "failed");
  expect([key.wanted(), key.playing(), key.making()]).toEqual([1, 1, false]);
  expect(key.problem()).toBe("Could not change the key.");
  key.reset();
  expect([key.wanted(), key.playing(), key.problem()]).toEqual([0, 0, ""]);
});

it("keeps the key when the backing track is chosen, and stops at six", async () => {
  key.change(1);
  await wait(400);
  await answer(0, "ready");
  setTrack("backing");
  expect([key.track(), key.playing(), key.making()]).toEqual(["song", 1, true]);
  await wait(400);
  await answer(1, "ready");
  expect([key.track(), key.playing()]).toEqual(["backing", 1]);
  for (let i = 0; i < 9; i++) key.change(1);
  expect(key.wanted()).toBe(6);
  expect([keyText(3), keyText(-3)]).toEqual(["+3", "−3"]);
});
