import { createRoot, createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import { useNightAudio } from "./useNightAudio";

const node = () => ({ connect: vi.fn(), disconnect: vi.fn() });
const audio = vi.hoisted(() => ({ made: 0, closed: 0 }));
class FakeContext {
  state = "running";
  destination = {};
  constructor() {
    audio.made += 1;
  }
  createBiquadFilter() {
    return { ...node(), type: "", frequency: { value: 0 }, Q: { value: 0 }, gain: { value: 0 } };
  }
  createDynamicsCompressor() {
    const param = () => ({ value: 0 });
    return {
      ...node(),
      threshold: param(),
      knee: param(),
      ratio: param(),
      attack: param(),
      release: param(),
    };
  }
  createGain() {
    return { ...node(), gain: { value: 1 } };
  }
  createMediaElementSource() {
    return node();
  }
  createAnalyser() {
    return { ...node(), fftSize: 0, smoothingTimeConstant: 0 };
  }
  resume() {
    return Promise.resolve();
  }
  close() {
    audio.closed += 1;
    return Promise.resolve();
  }
}

afterEach(() => {
  vi.unstubAllGlobals();
  audio.made = 0;
  audio.closed = 0;
});

const hook = (casting = false) => {
  vi.stubGlobal("AudioContext", FakeContext);
  const [night, setNight] = createSignal(false);
  let dispose = () => {};
  const h = createRoot((d) => {
    dispose = d;
    const video = document.createElement("video");
    return useNightAudio({
      video: () => video,
      nightMode: night,
      setNightMode: setNight,
      isCasting: () => casting,
    });
  });
  return { h, night, dispose };
};

it("makes the audio chain on first use and turns night mode on and off", () => {
  const { h, night, dispose } = hook();
  expect(h.ready()).toBe(false);
  h.toggle();
  expect(night()).toBe(true);
  expect(h.ready()).toBe(true);
  h.toggle();
  expect(night()).toBe(false);
  expect(audio.made).toBe(1);
  h.close();
  expect(audio.closed).toBe(1);
  dispose();
});

it("leaves night mode alone while casting", () => {
  const { h, night, dispose } = hook(true);
  h.toggle();
  expect(night()).toBe(false);
  expect(h.ready()).toBe(false);
  dispose();
});
