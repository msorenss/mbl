import { expect, it } from "vitest";
import { detectPitch, hzToMidi, pitchClassDistance } from "./pitch";

const RATE = 48_000;
function tone(hz: number, amplitude = 0.4, n = 2048, harmonics = false): Float32Array {
  const block = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    block[i] = amplitude * Math.sin(2 * Math.PI * hz * t);
    // A voice has overtones; the fundamental must still win.
    if (harmonics) block[i] += 0.3 * amplitude * Math.sin(2 * Math.PI * 2 * hz * t);
  }
  return block;
}

it("finds a sung note's pitch within a few cents", () => {
  for (const hz of [110, 196, 261.63, 440, 659.25]) {
    const pitch = detectPitch(tone(hz, 0.4, 2048, true), RATE);
    expect(pitch).not.toBeNull();
    expect(Math.abs(hzToMidi(pitch?.hz ?? 0) - hzToMidi(hz))).toBeLessThan(0.1);
    expect(pitch?.clarity).toBeGreaterThan(0.8);
  }
});

it("ignores silence and noise", () => {
  expect(detectPitch(tone(220, 0.001), RATE)).toBeNull();
  let seed = 1;
  const noise = new Float32Array(2048).map(() => {
    seed = (seed * 16807) % 2147483647;
    return (seed / 2147483647 - 0.5) * 0.8;
  });
  expect(detectPitch(noise, RATE)).toBeNull();
});

it("measures notes and octave-free distances", () => {
  expect(hzToMidi(440)).toBe(69);
  expect(Math.round(hzToMidi(261.63))).toBe(60);
  expect(pitchClassDistance(72, 60)).toBe(0);
  expect(pitchClassDistance(61, 72)).toBe(1);
  expect(pitchClassDistance(59, 60)).toBe(-1);
  expect(pitchClassDistance(66, 60)).toBe(6);
});
