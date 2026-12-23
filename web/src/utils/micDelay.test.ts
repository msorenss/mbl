import { expect, it } from "vitest";
import { agreed, clickStart } from "./micDelay";

const RATE = 48000;
/** Half a second of soft noise and a low tone, with a click at `at` seconds. */
function heard(at: number | null, level = 0.05): Float32Array {
  let seed = 1;
  const block = new Float32Array(RATE / 2);
  for (let i = 0; i < block.length; i++) {
    seed = (seed * 16807) % 2147483647;
    block[i] = (seed / 2147483647 - 0.5) * 0.004 + 0.05 * Math.sin((2 * Math.PI * 220 * i) / RATE);
    const t = at === null ? -1 : i / RATE - at;
    if (t >= 0 && t < 0.012) block[i] += level * Math.sin(2 * Math.PI * 3000 * t);
  }
  return block;
}

it("finds a click over noise and a voice within a millisecond", () => {
  for (const at of [0.031, 0.2, 0.37]) {
    const start = clickStart(heard(at), RATE);
    expect(start).not.toBeNull();
    expect(Math.abs((start ?? 0) / RATE - at)).toBeLessThan(0.001);
  }
  expect(clickStart(heard(null), RATE)).toBeNull();
  expect(clickStart(new Float32Array(1000), RATE)).toBeNull();
});

it("needs three clicks that agree", () => {
  expect(agreed([80, 82, 79, 300, 81, 10])).toBe(81);
  expect(agreed([80, 200, 320])).toBeNull();
  expect(agreed([])).toBeNull();
});
