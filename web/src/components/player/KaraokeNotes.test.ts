import { expect, it } from "vitest";
import { layoutLine, lineAt, pitchWindow } from "../../utils/karaokeLayout";

const note = (startMs: number, durationMs: number, pitch: number, kind = "normal") =>
  ({ startMs, durationMs, pitch, text: "la", kind }) as const;

const lines = [
  { startMs: 1000, endMs: 2000, notes: [note(1000, 500, 0), note(1500, 500, 4, "golden")] },
  { startMs: 5000, endMs: 6000, notes: [note(5000, 1000, 2, "freestyle")] },
] as never;

it("shows the line being sung, then the next one through a pause", () => {
  expect(lineAt(lines, 0)).toBe((lines as { startMs: number }[])[0]);
  expect(lineAt(lines, 1500)).toBe((lines as { startMs: number }[])[0]);
  expect(lineAt(lines, 3000)).toBe((lines as { startMs: number }[])[1]);
  expect(lineAt(lines, 7000)).toBeNull();
});

it("draws at least an octave, higher notes higher, and fills what has been sung", () => {
  expect(pitchWindow([note(0, 1, 0), note(0, 1, 4)] as never)).toEqual([-4, 8]);
  expect(pitchWindow([note(0, 1, 9, "freestyle")] as never)).toEqual([-6, 6]);
  const [low, high] = layoutLine((lines as never[])[0], 1750);
  expect(low.x).toBe(0);
  expect(low.w).toBe(0.5);
  expect(high.y).toBeLessThan(low.y);
  expect(low.sung).toBe(1);
  expect(high.sung).toBe(0.5);
});
