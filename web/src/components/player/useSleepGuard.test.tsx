import { createRoot } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import { AUTOPLAY_LIMIT, countAutoplay } from "../../utils/sleepGuard";
import { StillWatching } from "./StillWatching";
import { useSleepGuard } from "./useSleepGuard";

afterEach(() => {
  sessionStorage.clear();
  document.body.innerHTML = "";
  vi.useRealTimers();
});

const guard = () => {
  const actions = { pause: vi.fn(), stop: vi.fn(), play: vi.fn() };
  let dispose = () => {};
  const g = createRoot((d) => {
    dispose = d;
    return useSleepGuard(actions);
  });
  return { g, actions, dispose };
};

it("asks before another title starts on its own and runs it on Keep watching", () => {
  const { g, dispose } = guard();
  const start = vi.fn();
  g.autoAdvance(start);
  expect(start).toHaveBeenCalledTimes(1);
  for (let i = 1; i < AUTOPLAY_LIMIT; i++) countAutoplay();
  g.autoAdvance(start);
  expect(start).toHaveBeenCalledTimes(1);
  expect(g.askStill()).toBe("autoplay");
  g.keepWatching();
  expect(start).toHaveBeenCalledTimes(2);
  expect(g.askStill()).toBeNull();
  dispose();
});

it("stops instead of advancing when the timer is set to the end of the title", () => {
  const { g, actions, dispose } = guard();
  const start = vi.fn();
  g.chooseSleep(-1);
  g.autoAdvance(start);
  expect(start).not.toHaveBeenCalled();
  expect(actions.stop).toHaveBeenCalledTimes(1);
  expect(g.sleepChoice()).toBe(0);
  dispose();
});

it("pauses when the sleep timer runs out, and Keep watching plays again", () => {
  vi.useFakeTimers();
  const { g, actions, dispose } = guard();
  g.chooseSleep(15);
  vi.advanceTimersByTime(15 * 60_000 + 5_000);
  expect(actions.pause).toHaveBeenCalledTimes(1);
  expect(g.askStill()).toBe("timer");
  g.keepWatching();
  expect(actions.play).toHaveBeenCalledTimes(1);
  dispose();
});

it("says why it asks and offers both answers", () => {
  const keep = vi.fn();
  const stop = vi.fn();
  const dispose = render(
    () => <StillWatching reason="timer" onKeepWatching={keep} onStop={stop} />,
    document.body,
  );
  expect(document.body.textContent).toContain("The sleep timer paused playback.");
  const buttons = [...document.querySelectorAll("button")];
  buttons.find((b) => b.textContent === "Keep watching")?.click();
  buttons.find((b) => b.textContent === "Stop")?.click();
  expect(keep).toHaveBeenCalledTimes(1);
  expect(stop).toHaveBeenCalledTimes(1);
  dispose();
});
