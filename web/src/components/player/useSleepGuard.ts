import { createSignal, onCleanup } from "solid-js";
import {
  countAutoplay,
  resetAutoplay,
  type SleepChoice,
  shouldAsk,
  sleepDeadline,
} from "../../utils/sleepGuard";

export type StillWatchingReason = "autoplay" | "timer";

/**
 * The sleep timer and "Are you still watching?": pauses when the timer runs out, and asks
 * before starting the next title on its own after several have played unattended.
 */
export function useSleepGuard(actions: { pause: () => void; stop: () => void; play: () => void }) {
  const [sleepChoice, setSleepChoice] = createSignal<SleepChoice>(0);
  const [sleepAt, setSleepAt] = createSignal<number | null>(null);
  const [askStill, setAskStill] = createSignal<StillWatchingReason | null>(null);
  let pendingAdvance: (() => void) | null = null;

  const sleepTimer = window.setInterval(() => {
    const at = sleepAt();
    if (at !== null && Date.now() >= at) {
      setSleepAt(null);
      setSleepChoice(0);
      actions.pause();
      setAskStill("timer");
    }
  }, 5000);
  onCleanup(() => window.clearInterval(sleepTimer));

  const chooseSleep = (choice: SleepChoice) => {
    setSleepChoice(choice);
    setSleepAt(sleepDeadline(choice, Date.now()));
  };

  /** Starts the next title on its own, unless the sleep guard says to ask first. */
  const autoAdvance = (start: () => void) => {
    if (sleepChoice() === -1) {
      setSleepChoice(0);
      actions.stop();
      return;
    }
    if (shouldAsk()) {
      setAskStill("autoplay");
      pendingAdvance = start;
      return;
    }
    countAutoplay();
    start();
  };

  const keepWatching = () => {
    resetAutoplay();
    setAskStill(null);
    const next = pendingAdvance;
    pendingAdvance = null;
    if (next) next();
    else actions.play();
  };

  const stopWatching = () => {
    setAskStill(null);
    pendingAdvance = null;
    actions.stop();
  };

  return { sleepChoice, chooseSleep, askStill, autoAdvance, keepWatching, stopWatching };
}
