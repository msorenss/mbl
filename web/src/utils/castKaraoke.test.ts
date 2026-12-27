import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  KARAOKE_NAMESPACE,
  karaokeInbox,
  karaokeMessages,
  readSong,
  type TvSong,
} from "./castKaraoke";
import { drawKaraoke, installKaraokeView } from "./castKaraokeView";

const MEDIA = "http://192.168.1.20:8420/api/v1/online/playback/abc/index.m3u8?token=secret";
const song = (lines = 2): TvSong => ({
  lines: Array.from({ length: lines }, (_, i) => ({
    startMs: 10_000 + i * 5000,
    text: `Räd "${i}" 歌`,
    words: [
      { startMs: 10_000 + i * 5000, text: "Räd " },
      { startMs: 11_000 + i * 5000, text: `"${i}" 歌` },
    ],
  })),
  voices: [
    {
      name: null,
      lines: [
        {
          startMs: 10_000,
          endMs: 14_000,
          notes: [{ startMs: 10_000, durationMs: 1000, pitch: 3, kind: "golden", text: "Räd" }],
        },
      ],
    },
  ],
});

/** Notes what is drawn instead of drawing it. */
const pen = () => {
  const texts: string[] = [];
  const rects: number[][] = [];
  const target: Record<string, unknown> = {
    texts,
    rects,
    createLinearGradient: () => ({ addColorStop: () => undefined }),
    measureText: (text: string) => ({ width: text.length * 20 }),
    fillText: (text: string) => texts.push(text),
    fillRect: (...at: number[]) => rects.push(at),
  };
  return new Proxy(target, {
    get: (t, key) => (key in t ? t[key as string] : () => undefined),
  }) as unknown as CanvasRenderingContext2D & { texts: string[]; rects: number[][] };
};

it("sends a long song in parts a receiver takes, without the video's token", () => {
  const long = song(1500);
  const messages = karaokeMessages(MEDIA, "s1", long);
  expect(messages.length).toBeGreaterThan(2);
  for (const message of messages) {
    expect(new TextEncoder().encode(JSON.stringify(message)).length).toBeLessThan(60_000);
    expect(JSON.stringify(message)).not.toContain("secret");
  }
  const inbox = karaokeInbox();
  const got = messages.map((m) => inbox(m));
  expect(got.slice(0, -1).every((g) => g === null)).toBe(true);
  expect(got.at(-1)?.media).toBe("/api/v1/online/playback/abc/index.m3u8");
  expect(got.at(-1)?.song.lines).toEqual(long.lines);
  // The parts of two songs are never mixed.
  const mixed = karaokeInbox();
  expect(mixed(messages[0])).toBeNull();
  const other = karaokeMessages(MEDIA, "s2", song())[0];
  expect(mixed(other)?.song.lines).toHaveLength(2);
});

it("leaves out what is not a song", () => {
  const inbox = karaokeInbox();
  for (const bad of [null, "x", {}, { type: "song" }, { type: "song", schemaVersion: 2 }])
    expect(inbox(bad)).toBeNull();
  expect(readSong("{")).toBeNull();
  expect(readSong('{"lines":[{"text":"no time"}]}')).toBeNull();
  const read = readSong(
    JSON.stringify({
      lines: [{ startMs: 1, text: "a".repeat(9000), words: "x" }, null, { startMs: "2" }],
      voices: [
        { lines: [{ startMs: 0, endMs: 5, notes: [{ startMs: 0, durationMs: 1, pitch: 0 }] }] },
      ],
    }),
  );
  expect(read?.lines).toHaveLength(1);
  expect(read?.lines[0].text).toHaveLength(400);
  expect(read?.voices[0].lines[0].notes).toEqual([]);
});

it("draws the line with its words, the next line, the notes and the count-in", () => {
  const c = pen();
  drawKaraoke(c, 1280, 324, song(), 11_500);
  expect(c.texts).toEqual(expect.arrayContaining(["Räd ", '"0" 歌', 'Räd "1" 歌']));
  // The shade, the note, its sung part and the playhead.
  expect(c.rects.length).toBe(4);
  const arcs = vi.fn();
  const early = pen();
  (early as unknown as { arc: unknown }).arc = arcs;
  drawKaraoke(early, 1280, 324, song(), 7500);
  expect(arcs).toHaveBeenCalledTimes(3);
});

let send: (data: unknown) => void;
let media: string;
let state: string;
let active: number[];
const player = {
  getCurrentTimeSec: () => 11,
  getPlayerState: () => state,
  getMediaInformation: () => ({ contentId: media }),
  getTextTracksManager: () => ({
    getActiveTracks: () => active.map((trackId) => ({ trackId })),
    setActiveByIds: (ids: number[]) => {
      active = ids;
    },
  }),
};
const canvas = () => document.querySelector("canvas");

beforeEach(() => {
  vi.useFakeTimers();
  media = MEDIA;
  state = "PLAYING";
  active = [1];
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation((() => pen()) as never);
  installKaraokeView(
    {
      addCustomMessageListener: (namespace: string, listener: (e: { data: unknown }) => void) => {
        expect(namespace).toBe(KARAOKE_NAMESPACE);
        send = (data) => listener({ data });
      },
    } as never,
    player,
  );
});
afterEach(() => {
  send({ type: "clear" });
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

it("takes the place of the text track, and gives it back", () => {
  for (const message of karaokeMessages(MEDIA, "a", song())) send(message);
  expect(canvas()).not.toBeNull();
  expect(active).toEqual([]);
  // A track chosen meanwhile is hidden too, and is the one that comes back.
  active = [2];
  vi.advanceTimersByTime(100);
  expect(active).toEqual([]);
  send(JSON.stringify({ type: "clear" }));
  expect(canvas()).toBeNull();
  expect(active).toEqual([2]);
});

it("goes with the media it was sent for", () => {
  for (const message of karaokeMessages(MEDIA, "a", song())) send(message);
  media = "http://192.168.1.20:8420/api/v1/online/playback/next/index.m3u8";
  active = [1];
  vi.advanceTimersByTime(300);
  expect(canvas()).toBeNull();
  expect(active).toEqual([1]);
});

it("does not leave the last picture when the video ends", () => {
  for (const message of karaokeMessages(MEDIA, "a", song())) send(message);
  state = "IDLE";
  vi.advanceTimersByTime(300);
  expect(canvas()).toBeNull();
  // The same video once more: the song is still there.
  state = "PLAYING";
  vi.advanceTimersByTime(300);
  expect(canvas()).not.toBeNull();
});

it("gives the text back when the TV cannot draw", () => {
  vi.mocked(HTMLCanvasElement.prototype.getContext).mockImplementation((() => {
    throw new Error("no canvas");
  }) as never);
  for (const message of karaokeMessages(MEDIA, "a", song())) send(message);
  expect(canvas()).toBeNull();
  expect(active).toEqual([1]);
});
