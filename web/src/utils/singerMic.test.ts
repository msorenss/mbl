import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DEFAULT_MIC } from "./microphones";
import { SingerMic } from "./singerMic";

vi.mock("./pitch", async (original) => ({
  ...(await original<typeof import("./pitch")>()),
  // The level of the block says what is "sung": the tests' microphones fill it.
  detectPitch: (block: Float32Array) => (block[0] > 0 ? { hz: 440, clarity: block[0] } : null),
}));

const track = {
  stop: vi.fn(),
  onended: null as (() => void) | null,
  getSettings: () => ({ latency: 0.02 }),
};
const stream = { getTracks: () => [track], getAudioTracks: () => [track] };
let sound = 0;
let closed = 0;
let resumed = 0;
let splitOutput: number | null = null;
let give: (s: unknown) => void = () => {};

beforeEach(() => {
  sound = 1;
  closed = 0;
  resumed = 0;
  splitOutput = null;
  track.stop.mockReset();
  track.onended = null;
  vi.stubGlobal(
    "AudioContext",
    class {
      sampleRate = 48_000;
      outputLatency = 0.03;
      baseLatency = 0.01;
      state = "suspended";
      createAnalyser = () => ({
        fftSize: 2048,
        getFloatTimeDomainData(block: Float32Array) {
          block.fill(sound);
        },
      });
      createMediaStreamSource = () => ({ connect() {} });
      createChannelSplitter = () => ({
        connect(_node: unknown, output: number) {
          splitOutput = output;
        },
      });
      resume = async () => {
        resumed += 1;
      };
      close = async () => {
        closed += 1;
      };
    },
  );
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: { getUserMedia: () => new Promise((resolve) => (give = resolve)) },
  });
});
afterEach(() => vi.unstubAllGlobals());

const started = async (mic: SingerMic, choice = DEFAULT_MIC, remote = false) => {
  const done = mic.start(choice, remote);
  give(stream);
  return done;
};

it("gives what is sung, and nothing when it is unclear, silent or stopped", async () => {
  const mic = new SingerMic();
  expect(mic.read().midi).toBeNull();
  expect(await started(mic)).toBe(true);
  expect(resumed).toBe(1);
  expect(mic.read().midi).toBeCloseTo(69);
  sound = 0.5;
  expect(mic.read().midi).toBeNull();
  sound = 0;
  expect(mic.read().midi).toBeNull();
  sound = 1;
  mic.stop();
  expect(mic.read().midi).toBeNull();
  expect(track.stop).toHaveBeenCalledTimes(1);
  expect(closed).toBe(1);
});

it("counts the way through the speakers only when the music plays here", async () => {
  const half = (500 * 2048) / 48_000;
  const here = new SingerMic();
  await started(here);
  expect(here.latencyMs).toBeCloseTo(60 + half);
  const room = new SingerMic();
  await started(room, DEFAULT_MIC, true);
  expect(room.latencyMs).toBeCloseTo(20 + half);
});

it("listens to one side", async () => {
  await started(new SingerMic(), { deviceId: "usb", label: "Pair", side: "right" });
  expect(splitOutput).toBe(1);
  await started(new SingerMic(), { deviceId: "usb", label: "Pair", side: "left" });
  expect(splitOutput).toBe(0);
});

it("says when the microphone is pulled out, but not when it is stopped", async () => {
  const mic = new SingerMic();
  mic.onEnded = vi.fn();
  await started(mic);
  track.onended?.();
  expect(mic.onEnded).toHaveBeenCalledTimes(1);
  mic.stop();
  expect(track.onended).toBeNull();
});

it("lets go of a microphone that is allowed after the singer has left", async () => {
  const mic = new SingerMic();
  const done = mic.start(DEFAULT_MIC, false);
  mic.stop();
  give(stream);
  expect(await done).toBe(false);
  expect(track.stop).toHaveBeenCalledTimes(1);
  expect(mic.read().midi).toBeNull();
});
