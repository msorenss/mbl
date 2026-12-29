import { expect, it } from "vitest";
import { canImprove, type StemStatus, stemsLabel } from "./useStems";

const status = (over: Partial<StemStatus>): StemStatus => ({
  itemId: 1,
  state: "none",
  engineInstalled: true,
  canSeparate: true,
  ...over,
});

it("offers a separation to admins and shows its progress", () => {
  expect(stemsLabel(null)).toBeNull();
  expect(stemsLabel(status({}))).toBe("Make backing track (AI)");
  expect(stemsLabel(status({}), true)).toBeNull();
  expect(stemsLabel(status({ canSeparate: false }))).toBeNull();
  expect(stemsLabel(status({ state: "queued" }))).toBe("Separating the voice…");
  expect(stemsLabel(status({ state: "running", progress: 0.424 }))).toBe(
    "Separating the voice… 42 %",
  );
  expect(stemsLabel(status({ state: "failed", error: "x" }))).toBe(
    "Try separating the voice again",
  );
  expect(stemsLabel(status({ state: "ready", notes: 3 }))).toBeNull();
});

it("offers to make a finished song again only with a better model", () => {
  expect(canImprove(null)).toBe(false);
  expect(canImprove(status({ state: "ready", model: "fast", canImprove: true }))).toBe(true);
  expect(canImprove(status({ state: "ready", model: "best" }))).toBe(false);
  expect(canImprove(status({ state: "running", model: "fast", canImprove: true }))).toBe(false);
});
