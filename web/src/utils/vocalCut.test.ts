import { afterEach, expect, it, vi } from "vitest";
import type { AudioGraph } from "./audioGraph";
import {
  cutAmount,
  effectiveVocalLevel,
  nextVocalLevel,
  setVocalCut,
  storedVocalLevel,
  storeVocalLevel,
  vocalLevels,
} from "./vocalCut";

afterEach(() => localStorage.clear());

const node = (extra: object = {}) => ({ connect: vi.fn(), disconnect: vi.fn(), ...extra });

function fakeGraph() {
  const made: Record<string, ReturnType<typeof node>[]> = { gain: [], filter: [] };
  const ctx = {
    createChannelSplitter: () => node({ kind: "splitter" }),
    createChannelMerger: () => node({ kind: "merger" }),
    createGain: () => {
      const g = node({ gain: { value: 1 } });
      made.gain.push(g);
      return g;
    },
    createBiquadFilter: () => {
      const f = node({ type: "", frequency: { value: 0 } });
      made.filter.push(f);
      return f;
    },
  };
  const graph = {
    ctx,
    source: node(),
    music: node(),
    input: node(),
    analyser: node(),
  } as unknown as AudioGraph;
  return { graph, made };
}

it("steps normal → quieter → off and remembers the choice", () => {
  expect(storedVocalLevel()).toBe("normal");
  expect(nextVocalLevel("normal")).toBe("quieter");
  expect(nextVocalLevel("off")).toBe("normal");
  storeVocalLevel("off");
  expect(storedVocalLevel()).toBe("off");
  expect(cutAmount("normal")).toBe(0);
  expect(cutAmount("off")).toBe(1);
});

it("takes the centre's voice band off both channels and puts the plain path back", () => {
  const { graph, made } = fakeGraph();
  setVocalCut(graph, "off");
  // The music now goes through the splitter, not straight to the input.
  expect(graph.music.disconnect).toHaveBeenCalled();
  const [lowcut, highcut] = made.filter as unknown as {
    type: string;
    frequency: { value: number };
  }[];
  expect([lowcut.type, lowcut.frequency.value]).toEqual(["highpass", 150]);
  expect([highcut.type, highcut.frequency.value]).toEqual(["lowpass", 5000]);
  const negative = made.gain[1] as unknown as { gain: { value: number } };
  expect(negative.gain.value).toBe(-1);
  setVocalCut(graph, "quieter");
  expect(negative.gain.value).toBe(-0.6);
  expect(made.gain).toHaveLength(2);
  setVocalCut(graph, "normal");
  expect(graph.music.connect).toHaveBeenLastCalledWith(graph.input);
});

it("offers the backing track only when the track has one", () => {
  expect(vocalLevels(false)).not.toContain("backing");
  const levels = vocalLevels(true);
  expect(nextVocalLevel("off", levels)).toBe("backing");
  expect(nextVocalLevel("backing", levels)).toBe("normal");
  storeVocalLevel("backing");
  expect(storedVocalLevel()).toBe("backing");
  expect(effectiveVocalLevel("backing", false)).toBe("off");
  expect(effectiveVocalLevel("backing", true)).toBe("backing");
  expect(cutAmount("backing")).toBe(0);
});
