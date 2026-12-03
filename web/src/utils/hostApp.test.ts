import { expect, it } from "vitest";
import { canCast, isWindowsApp } from "./hostApp";

const edge =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";

it("recognises the Windows app by its user agent", () => {
  expect(isWindowsApp(`${edge} MBLWindows/0.1.0`)).toBe(true);
  expect(canCast(`${edge} MBLWindows/0.1.0`)).toBe(false);
  expect(isWindowsApp(edge)).toBe(false);
  expect(canCast(edge)).toBe(true);
});
