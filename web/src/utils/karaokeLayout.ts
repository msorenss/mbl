import type { components } from "../api/schema";

// Where notes are drawn: shared by the web player and the Cast receiver, so nothing but types
// may be imported here.
type Line = components["schemas"]["KaraokeLine"];
type Note = components["schemas"]["KaraokeNote"];

/** The line on screen at `ms`: the one being sung, or the next one during a pause. */
export function lineAt(lines: readonly Line[], ms: number): Line | null {
  return lines.find((line) => line.endMs >= ms) ?? null;
}

export interface NoteBar {
  note: Note;
  /** Left edge and width as fractions of the line's length. */
  x: number;
  w: number;
  /** Top as a fraction of the lane's height (0 = highest pitch shown). */
  y: number;
  /** How much of the note has passed (0–1). */
  sung: number;
}

/** Shown pitch window: the line's own range, at least an octave, centred. */
export function pitchWindow(notes: readonly Note[]): [number, number] {
  const pitched = notes.filter((n) => n.kind === "normal" || n.kind === "golden");
  if (pitched.length === 0) return [-6, 6];
  const low = Math.min(...pitched.map((n) => n.pitch));
  const high = Math.max(...pitched.map((n) => n.pitch));
  const span = Math.max(12, high - low + 2);
  const mid = (low + high) / 2;
  return [mid - span / 2, mid + span / 2];
}

/** Where each note of `line` is drawn at `ms`. */
export function layoutLine(line: Line, ms: number): NoteBar[] {
  const length = Math.max(1, line.endMs - line.startMs);
  const [low, high] = pitchWindow(line.notes);
  const range = Math.max(1, high - low);
  return line.notes.map((note) => {
    const pitched = note.kind === "normal" || note.kind === "golden";
    const y = pitched ? (high - note.pitch) / range : 0.5;
    const sung =
      note.durationMs > 0
        ? Math.max(0, Math.min(1, (ms - note.startMs) / note.durationMs))
        : ms >= note.startMs
          ? 1
          : 0;
    return {
      note,
      x: (note.startMs - line.startMs) / length,
      w: Math.max(0.004, note.durationMs / length),
      y: Math.max(0, Math.min(1, y)),
      sung,
    };
  });
}
