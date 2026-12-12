import { afterEach, describe, expect, it, vi } from "vitest";
import {
  canCopy,
  crossfadeSeconds,
  fadeGain,
  fadeIn,
  setCrossfadeSeconds,
  shouldCrossfade,
  startTail,
  stopTail,
  takeFadeIn,
} from "./crossfade";

afterEach(() => {
  stopTail();
  vi.useRealTimers();
  localStorage.clear();
});

describe("crossfade", () => {
  it("keeps only the offered lengths", () => {
    expect(crossfadeSeconds()).toBe(0);
    setCrossfadeSeconds(6);
    expect(crossfadeSeconds()).toBe(6);
    setCrossfadeSeconds(7);
    expect(crossfadeSeconds()).toBe(0);
  });

  it("does not fade between tracks of one album or into nothing", () => {
    expect(shouldCrossfade(6, { itemId: 1, albumId: 5 }, { itemId: 2, albumId: 9 }, 200)).toBe(
      true,
    );
    expect(shouldCrossfade(6, { itemId: 1, albumId: 5 }, { itemId: 2, albumId: 5 }, 200)).toBe(
      false,
    );
    expect(shouldCrossfade(6, { itemId: 1 }, null, 200)).toBe(false);
    expect(shouldCrossfade(0, { itemId: 1 }, { itemId: 2 }, 200)).toBe(false);
    expect(shouldCrossfade(6, { itemId: 1 }, { itemId: 2 }, 15)).toBe(false);
  });

  it("copies files but not HLS or blob sources", () => {
    expect(canCopy("http://x/api/v1/stream/direct/4?token=a")).toBe(true);
    expect(canCopy("http://x/api/v1/stream/hls/s/master.m3u8")).toBe(false);
    expect(canCopy("blob:http://x/123")).toBe(false);
    expect(canCopy("")).toBe(false);
  });

  it("fades with equal power", () => {
    expect(fadeGain(0, true)).toBeCloseTo(0);
    expect(fadeGain(1, true)).toBeCloseTo(1);
    expect(fadeGain(0, false)).toBeCloseTo(1);
    const half = fadeGain(0.5, true) ** 2 + fadeGain(0.5, false) ** 2;
    expect(half).toBeCloseTo(1);
  });

  it("plays the end of a track in a copy that fades out, then hands a fade-in on", async () => {
    vi.useFakeTimers();
    const el = {
      currentSrc: "http://x/api/v1/stream/direct/4?token=a",
      currentTime: 100,
      volume: 0.8,
      muted: false,
      playbackRate: 1,
    } as unknown as HTMLMediaElement;
    const listeners: Record<string, () => void> = {};
    const copy = {
      volume: 1,
      currentTime: 0,
      ended: false,
      addEventListener: (name: string, fn: () => void) => {
        listeners[name] = fn;
      },
      play: () => {
        queueMicrotask(() => listeners.playing?.());
        return Promise.resolve();
      },
      pause: vi.fn(),
      removeAttribute: vi.fn(),
      load: vi.fn(),
    } as unknown as HTMLAudioElement;
    const started = startTail(el, 4, () => copy);
    await vi.advanceTimersByTimeAsync(1);
    expect(await started).toBe(true);
    expect(copy.currentTime).toBe(100);
    expect(el.muted).toBe(true);
    await vi.advanceTimersByTimeAsync(2000);
    expect(copy.volume).toBeLessThan(0.8);
    expect(copy.volume).toBeGreaterThan(0);
    await vi.advanceTimersByTimeAsync(2100);
    expect(copy.pause).toHaveBeenCalled();
    expect(takeFadeIn()).toBe(4);
    expect(takeFadeIn()).toBeNull();
  });

  it("refuses HLS sources and fades the next track in", () => {
    vi.useFakeTimers();
    const hls = { currentSrc: "blob:x" } as HTMLMediaElement;
    return startTail(hls, 4).then((ok) => {
      expect(ok).toBe(false);
      const next = { volume: 1 } as HTMLMediaElement;
      fadeIn(next, 2, () => 0.6);
      expect(next.volume).toBe(0);
      vi.advanceTimersByTime(1000);
      expect(next.volume).toBeGreaterThan(0.2);
      vi.advanceTimersByTime(1100);
      expect(next.volume).toBeCloseTo(0.6);
    });
  });
});
