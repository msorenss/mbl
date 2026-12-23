/**
 * The shifts offered for a track's lyrics timing, with the current one always among them, and
 * small steps around one MBL found itself (a video may start minutes before the music).
 */
export function lyricsOffsetChoices(current: number): number[] {
  const steps = [-5000, -2000, -1000, -500, -250, -100, 0, 100, 250, 500, 1000, 2000, 5000];
  const near = steps.includes(current)
    ? []
    : [-1000, -500, -250, -100, 100, 250, 500, 1000].map((step) => current + step);
  return Array.from(new Set([...steps, ...near, current])).sort((a, b) => a - b);
}

/** "Words 0.5 s later", "On time", "Words 1 s earlier". */
export function lyricsOffsetLabel(ms: number): string {
  if (ms === 0) return "On time";
  const seconds = String(Number((Math.abs(ms) / 1000).toFixed(2)));
  return ms > 0 ? `Words ${seconds} s later` : `Words ${seconds} s earlier`;
}
