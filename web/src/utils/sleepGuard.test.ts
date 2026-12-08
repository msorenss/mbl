import { beforeEach, describe, expect, it } from "vitest";
import {
  AUTOPLAY_LIMIT,
  countAutoplay,
  resetAutoplay,
  shouldAsk,
  sleepDeadline,
} from "./sleepGuard";

describe("sleep guard", () => {
  beforeEach(() => sessionStorage.clear());

  it("asks after several titles started on their own, until someone touches the player", () => {
    for (let i = 0; i < AUTOPLAY_LIMIT - 1; i++) countAutoplay();
    expect(shouldAsk()).toBe(false);
    countAutoplay();
    expect(shouldAsk()).toBe(true);
    resetAutoplay();
    expect(shouldAsk()).toBe(false);
  });

  it("timer deadlines", () => {
    expect(sleepDeadline(30, 1000)).toBe(1000 + 30 * 60_000);
    expect(sleepDeadline(0, 1000)).toBeNull();
    expect(sleepDeadline(-1, 1000)).toBeNull();
  });
});
