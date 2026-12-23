import { expect, it } from "vitest";
import { partToSkip } from "./skipNonMusic";

it("skips a part once, and not when it is about to end", () => {
  const parts = [{ startMs: 0, endMs: 23_000 }];
  expect(partToSkip(parts, 100, new Set())).toBe(parts[0]);
  expect(partToSkip(parts, 100, new Set([0]))).toBeUndefined();
  expect(partToSkip(parts, 22_800, new Set())).toBeUndefined();
  expect(partToSkip(parts, 30_000, new Set())).toBeUndefined();
});
