import { afterEach, expect, it, vi } from "vitest";
import { hourOf } from "./cameras";
import { clockAt, clockText, gapsIn } from "./recordingClock";

afterEach(() => {
  vi.unstubAllEnvs();
});

const start = Date.UTC(2026, 11, 26, 6, 0);
const hour = [
  { position: 0, start, duration: 60_000 },
  { position: 60_000, start: start + 62_000, duration: 60_000 },
  { position: 120_000, start: start + 20 * 60_000, duration: 60_000 },
];

it("follows the recording and jumps over what was left out", () => {
  expect(clockAt(hour, 0)).toBe(start);
  expect(clockAt(hour, 59_000)).toBe(start + 59_000);
  expect(clockAt(hour, 119_999)).toBe(start + 121_999);
  expect(clockAt(hour, 120_000)).toBe(start + 20 * 60_000);
  // A video a little longer than Frigate said stays at the last moment.
  expect(clockAt(hour, 999_000)).toBe(start + 21 * 60_000);
  expect(clockAt([], 0)).toBeUndefined();
});

it("marks gaps, but not a camera that only began a new file", () => {
  expect(gapsIn(hour)).toEqual([
    { position: 120_000, from: start + 122_000, to: start + 20 * 60_000 },
  ]);
  expect(gapsIn(hour.slice(0, 1))).toEqual([]);
});

it("shows the hour that was chosen in the list, in this device's time zone", () => {
  for (const place of ["Europe/Stockholm", "America/New_York", "Asia/Kolkata"]) {
    vi.stubEnv("TZ", place);
    expect(clockText(hourOf("2026-07-01", 7).start, "sv"), place).toBe("07:00:00");
    expect(clockText(hourOf("2026-12-26", 7).start, "sv"), place).toBe("07:00:00");
  }
});

it("goes with the clocks when summer time begins and ends", () => {
  vi.stubEnv("TZ", "Europe/Stockholm");
  // Without gaps, over 01:00 UTC on both days.
  const over = (month: number, day: number) => {
    const parts = [{ position: 0, start: Date.UTC(2026, month, day, 0, 59, 50), duration: 20_000 }];
    expect(gapsIn(parts)).toEqual([]);
    return [9_000, 10_000].map((at) => clockText(clockAt(parts, at) ?? 0, "sv"));
  };
  expect(over(2, 29)).toEqual(["01:59:59", "03:00:00"]);
  expect(over(9, 25)).toEqual(["02:59:59", "02:00:00"]);
});
