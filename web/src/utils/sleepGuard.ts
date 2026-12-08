/**
 * The sleep guard: a sleep timer, and "Are you still watching?" after several titles in a row
 * started on their own without anyone touching the player.
 */

/** Titles that may start on their own before MBL asks. */
export const AUTOPLAY_LIMIT = 3;

/** Sleep timer choices in minutes; -1 = at the end of this title. */
export const SLEEP_CHOICES = [0, 15, 30, 45, 60, 90, -1] as const;
export type SleepChoice = (typeof SLEEP_CHOICES)[number];

const STREAK_KEY = "mbl.sleepGuard.streak";

/** Titles started on their own since someone last touched the player (this tab). */
export function autoplayStreak(): number {
  return Number(sessionStorage.getItem(STREAK_KEY)) || 0;
}

/** A title started on its own (Up next or the queue). */
export function countAutoplay(): number {
  const next = autoplayStreak() + 1;
  sessionStorage.setItem(STREAK_KEY, String(next));
  return next;
}

/** Someone pressed a key, clicked or tapped the player. */
export function resetAutoplay(): void {
  sessionStorage.removeItem(STREAK_KEY);
}

/** Whether MBL should ask before starting another title on its own. */
export function shouldAsk(): boolean {
  return autoplayStreak() >= AUTOPLAY_LIMIT;
}

/** When a timer chosen at `now` ends (ms), or null for off / end of title. */
export function sleepDeadline(choice: SleepChoice, now: number): number | null {
  return choice > 0 ? now + choice * 60_000 : null;
}
