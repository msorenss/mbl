import { describe, expect, it, vi } from "vitest";
import type { AudioGraph } from "./audioGraph";
import { followSong, setBackingTrack } from "./backingTrack";

describe("followSong", () => {
  it("leaves a backing that is with the song alone", () => {
    expect(followSong(10.01, 10, 1)).toEqual({ seek: false, rate: 1 });
  });
  it("slows a backing that is a little ahead and hurries one behind", () => {
    expect(followSong(10.1, 10, 1).rate).toBeLessThan(1);
    expect(followSong(9.9, 10, 1.5).rate).toBeGreaterThan(1.5);
  });
  it("jumps when they are far apart", () => {
    expect(followSong(12, 10, 1)).toEqual({ seek: true, rate: 1 });
  });
});

describe("setBackingTrack", () => {
  const node = () => ({ connect: vi.fn(), disconnect: vi.fn(), gain: { value: 1 } });

  it("silences the song but keeps its sound going somewhere, so its clock runs", () => {
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    const silence = node();
    const source = node();
    const input = node();
    const destination = {};
    const graph = {
      ctx: { destination, createGain: () => silence, createMediaElementSource: () => node() },
      source,
      input,
    } as unknown as AudioGraph;
    const song = document.createElement("video");
    setBackingTrack(graph, song, "/backing");
    expect(silence.gain.value).toBe(0);
    expect(silence.connect).toHaveBeenCalledWith(destination);
    expect(source.connect).toHaveBeenLastCalledWith(silence);
    setBackingTrack(graph, song, null);
    expect(source.connect).toHaveBeenLastCalledWith(input);
    vi.restoreAllMocks();
  });
});
