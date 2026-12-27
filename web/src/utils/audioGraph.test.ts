import { afterEach, expect, it, vi } from "vitest";
import { audioGraph, closeAudioGraph, existingAudioGraph } from "./audioGraph";

const made = vi.hoisted(() => ({ contexts: 0, sources: 0, closed: 0 }));
class FakeContext {
  state = "running";
  destination = { name: "speakers" };
  constructor() {
    made.contexts += 1;
  }
  createAnalyser() {
    return { connect: vi.fn(), fftSize: 0, smoothingTimeConstant: 0 };
  }
  createGain() {
    return { connect: vi.fn(), disconnect: vi.fn(), gain: { value: 1 } };
  }
  createMediaElementSource() {
    made.sources += 1;
    return { connect: vi.fn(), disconnect: vi.fn() };
  }
  close() {
    made.closed += 1;
    return Promise.resolve();
  }
}

afterEach(() => {
  vi.unstubAllGlobals();
  made.contexts = made.sources = made.closed = 0;
});

it("makes one graph per element, shared by every caller, and closes it once", () => {
  vi.stubGlobal("AudioContext", FakeContext);
  const el = document.createElement("audio");
  expect(existingAudioGraph(el)).toBeNull();
  const first = audioGraph(el);
  expect(first).not.toBeNull();
  expect(audioGraph(el)).toBe(first);
  expect(made.sources).toBe(1);
  // Source → music → input → analyser → speakers.
  expect(first?.source.connect).toHaveBeenCalledWith(first?.music);
  expect(first?.music.connect).toHaveBeenCalledWith(first?.input);
  expect(first?.input.connect).toHaveBeenCalledWith(first?.analyser);
  expect(first?.analyser.connect).toHaveBeenCalledWith(first?.ctx.destination);
  closeAudioGraph(el);
  closeAudioGraph(el);
  expect(made.closed).toBe(1);
  expect(existingAudioGraph(el)).toBeNull();
});

it("gives nothing when the browser has no Web Audio", () => {
  vi.stubGlobal("AudioContext", undefined);
  expect(audioGraph(document.createElement("audio"))).toBeNull();
});
