import { describe, expect, it, vi } from "vitest";
import type { AudioGraph } from "./audioGraph";
import { followSong, setBackingTrack } from "./backingTrack";
import { setVocalCut } from "./vocalCut";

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
    const music = node();
    const destination = {};
    const graph = {
      ctx: { destination, createGain: () => silence, createMediaElementSource: () => node() },
      source,
      music,
    } as unknown as AudioGraph;
    const song = document.createElement("video");
    setBackingTrack(graph, song, "/backing");
    expect(silence.gain.value).toBe(0);
    expect(silence.connect).toHaveBeenCalledWith(destination);
    expect(source.connect).toHaveBeenLastCalledWith(silence);
    setBackingTrack(graph, song, null);
    expect(source.connect).toHaveBeenLastCalledWith(music);
    vi.restoreAllMocks();
  });

  it("goes through the vocal cut, and either can be taken away without the other", () => {
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    /** A node that remembers where its sound goes. */
    const wired = (name: string) => {
      const to = new Set<unknown>();
      return {
        name,
        to,
        connect: (next: unknown) => to.add(next),
        disconnect: () => to.clear(),
        gain: { value: 1 },
        frequency: { value: 0 },
        type: "",
      };
    };
    type Wired = ReturnType<typeof wired>;
    const names = (from: Wired): string[] => [...from.to].map((n) => (n as Wired).name);
    const [source, music, input, speakers] = ["source", "music", "input", "speakers"].map(wired);
    source.connect(music);
    music.connect(input);
    const replacing = wired("replacing");
    const graph = {
      ctx: {
        destination: speakers,
        createGain: () => wired("gain"),
        createChannelSplitter: () => wired("splitter"),
        createChannelMerger: () => wired("merger"),
        createBiquadFilter: () => wired("filter"),
        createMediaElementSource: () => replacing,
      },
      source,
      music,
      input,
    } as unknown as AudioGraph;
    const song = document.createElement("video");

    setVocalCut(graph, "off");
    setBackingTrack(graph, song, "/in-another-key");
    expect(names(replacing)).toEqual(["music"]);
    expect(names(music)).toEqual(["splitter"]);
    expect(names(source)).toEqual(["gain"]); // Silenced.
    // The cut goes: the replacing track stays.
    setVocalCut(graph, "normal");
    expect(names(replacing)).toEqual(["music"]);
    expect(names(music)).toEqual(["input"]);
    // The replacing track goes: the cut stays.
    setVocalCut(graph, "off");
    setBackingTrack(graph, song, null);
    expect(names(replacing)).toEqual([]);
    expect(names(source)).toEqual(["music"]);
    expect(names(music)).toEqual(["splitter"]);
    vi.restoreAllMocks();
  });
});
