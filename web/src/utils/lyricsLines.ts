import type { components } from "../api/schema";

// Which line and word is sung when: shared by the web player and the Cast receiver, so nothing
// but types may be imported here.
type Lyrics = components["schemas"]["LyricsResponse"];
type Line = Lyrics["lines"][number];
export type LyricWord = components["schemas"]["LyricWord"];

const DEFAULT_WORD_MS = 2500;

/** Index of the line being sung at `ms`, or -1 before the first timed line. */
export function activeLine(lines: Lyrics["lines"], ms: number): number {
  let active = -1;
  for (let i = 0; i < lines.length; i++) {
    const start = lines[i].startMs;
    if (start === undefined || start === null) continue;
    if (start <= ms) active = i;
    else break;
  }
  return active;
}

/** Enhanced LRC words for a line, if the server returned word timestamps. */
export function lineWords(line: Line): LyricWord[] {
  return Array.isArray(line.words) ? line.words : [];
}

/** Index of the word being sung at `ms`, or -1 before the first word stamp. */
export function activeWord(words: readonly LyricWord[], ms: number): number {
  let active = -1;
  for (let i = 0; i < words.length; i++) {
    if (words[i].startMs <= ms) active = i;
    else break;
  }
  return active;
}

/** Progress (0–1) through `words[index]` at `ms`, using the next word or line start as its end. */
export function wordProgress(
  words: readonly LyricWord[],
  index: number,
  ms: number,
  nextLineStartMs?: number | null,
): number {
  const word = words[index];
  if (!word) return 0;
  if (ms < word.startMs) return 0;
  const nextStart =
    words[index + 1]?.startMs ??
    (nextLineStartMs !== undefined && nextLineStartMs !== null && nextLineStartMs > word.startMs
      ? nextLineStartMs
      : word.startMs + DEFAULT_WORD_MS);
  const span = nextStart - word.startMs;
  if (span <= 0) return 1;
  return Math.max(0, Math.min(1, (ms - word.startMs) / span));
}

/** About how long a line without word times is sung: by its length, never past the next line. */
export function sungLengthMs(text: string, startMs: number, nextStartMs?: number | null): number {
  const guess = Math.max(1500, text.trim().length * 180);
  const gap =
    nextStartMs !== undefined && nextStartMs !== null && nextStartMs > startMs
      ? nextStartMs - startMs
      : guess;
  return Math.min(gap, guess);
}

/** Progress (0–1) through a line without word times, over its estimated sung length. */
export function lineProgress(
  text: string,
  startMs: number,
  ms: number,
  nextStartMs?: number | null,
): number {
  if (ms <= startMs) return 0;
  return Math.min(1, (ms - startMs) / sungLengthMs(text, startMs, nextStartMs));
}

/** When the line at `index` is likely sung to the end. */
function lineEndMs(line: Line, nextStartMs?: number | null): number | null {
  const start = line.startMs;
  if (start === undefined || start === null) return null;
  const words = lineWords(line);
  if (words.length > 0) return words[words.length - 1].startMs + 800;
  return start + sungLengthMs(line.text, start, nextStartMs);
}

const COUNTDOWN_MS = 3000;
const PAUSE_MS = 4000;

/**
 * Dots left (3, 2, 1) before the next line when it follows the intro or a pause of 4 s or
 * more, so the singer knows when to come in; 0 otherwise.
 */
export function countdown(lines: Lyrics["lines"], current: number, ms: number): number {
  const next = lines[current + 1];
  const nextStart = next?.startMs;
  if (nextStart === undefined || nextStart === null) return 0;
  const left = nextStart - ms;
  if (left <= 0 || left > COUNTDOWN_MS) return 0;
  const end = current < 0 ? 0 : lineEndMs(lines[current], nextStart);
  if (end === null || nextStart - end < PAUSE_MS) return 0;
  return Math.ceil(left / 1000);
}
