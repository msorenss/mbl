import type { components } from "../api/schema";

export type RecordedPart = components["schemas"]["RecordedPart"];

/** What time it was at `position` (ms) in a recording; undefined when that is not known. */
export function clockAt(parts: RecordedPart[], position: number): number | undefined {
  // `findLast` is too new for older TVs.
  const part = parts.filter((p) => p.position <= position).pop() ?? parts[0];
  if (!part) return undefined;
  return part.start + Math.min(Math.max(0, position - part.position), part.duration);
}

/** A jump shorter than this is the camera starting a new file, not something left out. */
const SHORTEST_GAP_MS = 5_000;

/** Where the time jumps, because nothing was recorded in between. */
export function gapsIn(parts: RecordedPart[]): { position: number; from: number; to: number }[] {
  return parts.slice(1).flatMap((part, i) => {
    const from = parts[i].start + parts[i].duration;
    return part.start - from >= SHORTEST_GAP_MS
      ? [{ position: part.position, from, to: part.start }]
      : [];
  });
}

/** The time of day in the time zone of this device, as in the list of hours. */
export const clockText = (ms: number, locale: string) =>
  new Date(ms).toLocaleTimeString(locale, { timeStyle: "medium" });
