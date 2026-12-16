import { afterEach, describe, expect, it } from "vitest";
import {
  BeatDetector,
  bandLevels,
  easeLevels,
  nextVisualizerStyle,
  setVisualizerStyle,
  visualizerStyle,
} from "./visualizer";

afterEach(() => localStorage.clear());

describe("visualiser choice", () => {
  it("is off until chosen, remembers the choice and ignores junk", () => {
    expect(visualizerStyle()).toBe("off");
    setVisualizerStyle("bars");
    expect(visualizerStyle()).toBe("bars");
    localStorage.setItem("mbl.visualizer", "laser");
    expect(visualizerStyle()).toBe("off");
  });

  it("cycles off → rings → bars → wave → off", () => {
    expect(nextVisualizerStyle("off")).toBe("rings");
    expect(nextVisualizerStyle("rings")).toBe("bars");
    expect(nextVisualizerStyle("bars")).toBe("wave");
    expect(nextVisualizerStyle("wave")).toBe("off");
  });
});

describe("bandLevels", () => {
  // 1024 bins at 48 kHz: 23.4 Hz each.
  const bins = (hz: number) => {
    const out = new Uint8Array(1024);
    out[Math.round(hz / 23.4375)] = 255;
    return out;
  };

  it("puts a bass tone in the first bands and a treble tone in the last", () => {
    const bass = bandLevels(bins(60), 16, 48000);
    const treble = bandLevels(bins(12000), 16, 48000);
    expect(bass.indexOf(Math.max(...bass))).toBeLessThan(2);
    expect(treble.indexOf(Math.max(...treble))).toBeGreaterThan(13);
  });

  it("gives levels between 0 and 1 and silence as 0", () => {
    const loud = bandLevels(new Uint8Array(1024).fill(255), 32, 48000);
    expect(loud.every((v) => v === 1)).toBe(true);
    expect(bandLevels(new Uint8Array(1024), 32, 48000).every((v) => v === 0)).toBe(true);
    expect(loud).toHaveLength(32);
  });
});

it("rises fast and falls slowly", () => {
  const up = easeLevels([0], [1]);
  const down = easeLevels([1], [0]);
  expect(up[0]).toBeGreaterThan(0.5);
  expect(down[0]).toBeGreaterThan(0.8);
});

it("finds a beat in a bass hit, but not in a steady note or twice within the gap", () => {
  const beats = new BeatDetector();
  let t = 0;
  const feed = (bass: number, ms = 16) => {
    t += ms;
    return beats.feed(bass, t);
  };
  for (let i = 0; i < 100; i++) feed(0.3); // a steady note
  expect(feed(0.3)).toBe(false);
  expect(feed(0.9)).toBe(true);
  expect(feed(0.95)).toBe(false); // too soon
  expect(feed(0.1, 300)).toBe(false); // quiet
});
