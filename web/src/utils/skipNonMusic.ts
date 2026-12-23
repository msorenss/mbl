import type { components } from "../api/schema";

type SkipSegment = components["schemas"]["SkipSegment"];
const KEY = "mbl.online.skipNonMusic";

/** Whether this device skips the parts of music videos that are not music (on by default). */
export function skipsNonMusic(): boolean {
  try {
    return localStorage.getItem(KEY) !== "off";
  } catch {
    return true;
  }
}

export function setSkipsNonMusic(on: boolean): void {
  try {
    localStorage.setItem(KEY, on ? "on" : "off");
  } catch {
    // Private browsing: the choice lasts for this video.
  }
}

/** The part being played at `ms`, unless it is about to end or was skipped before. */
export function partToSkip(
  parts: readonly SkipSegment[],
  ms: number,
  skipped: ReadonlySet<number>,
): SkipSegment | undefined {
  return parts.find((p) => ms >= p.startMs && ms < p.endMs - 500 && !skipped.has(p.startMs));
}
