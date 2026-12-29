/** The largest shift the server takes. */
const FURTHEST_MS = 30_000;

/**
 * The shifts offered for a track's lyrics timing, with the current one always among them, and
 * small steps around it (a video may start minutes before the music). They are counted from `onTime`, the
 * shift MBL matched its own karaoke file at.
 */
export function lyricsOffsetChoices(shift: number, onTime = 0): number[] {
  const current = shift - onTime;
  const steps = [-5000, -2000, -1000, -500, -250, -100, 0, 100, 250, 500, 1000, 2000, 5000];
  const near =
    current === 0
      ? []
      : [-1000, -500, -250, -100, 100, 250, 500, 1000].map((step) => current + step);
  return Array.from(new Set([...steps, ...near, current]))
    .sort((a, b) => a - b)
    .map((step) => step + onTime)
    .filter((ms) => ms === shift || Math.abs(ms) <= FURTHEST_MS);
}

/** "Words 0.5 s later", "On time", "Words 1 s earlier". */
export function lyricsOffsetLabel(ms: number): string {
  if (ms === 0) return "On time";
  const seconds = String(Number((Math.abs(ms) / 1000).toFixed(2)));
  return ms > 0 ? `Words ${seconds} s later` : `Words ${seconds} s earlier`;
}
