import { expect, it } from "vitest";
import { fitSize, MAX_SIDE } from "./assistantImages";

it("scales pictures down to the long side models use, never up", () => {
  expect(fitSize(4000, 3000)).toEqual({ width: MAX_SIDE, height: 1176 });
  expect(fitSize(1080, 2400)).toEqual({ width: 706, height: MAX_SIDE });
  expect(fitSize(800, 600)).toEqual({ width: 800, height: 600 });
  expect(fitSize(0, 0)).toEqual({ width: 1, height: 1 });
});
