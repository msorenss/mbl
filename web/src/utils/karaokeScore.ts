import type { components } from "../api/schema";
import { pitchClassDistance } from "./pitch";

type Voice = components["schemas"]["KaraokeVoice"];
type Note = components["schemas"]["KaraokeNote"];

/** How strict the points are, chosen by each singer. */
export type KaraokeLevel = "easy" | "normal" | "hard";

/** UltraStar pitch 0 is middle C (MIDI 60). */
export const ULTRASTAR_C4 = 60;
/** A song is worth 10 000 points: 9 000 for the notes, 1 000 for whole lines. */
const NOTE_POINTS = 9000;
const LINE_POINTS = 1000;
/** Semitones off (octave ignored) that still count as right. */
export const LEVEL_TOLERANCE: Record<KaraokeLevel, number> = { easy: 2, normal: 1, hard: 0.5 };

export const LEVEL_NAMES: Record<KaraokeLevel, string> = {
  easy: "Easy",
  normal: "Normal",
  hard: "Hard",
};

const LEVEL_KEY = "mbl.karaoke.level";

/** The level last chosen on this device. */
export function storedLevel(): KaraokeLevel {
  try {
    const value = localStorage.getItem(LEVEL_KEY);
    return value === "easy" || value === "hard" ? value : "normal";
  } catch {
    return "normal";
  }
}

export function storeLevel(level: KaraokeLevel) {
  try {
    localStorage.setItem(LEVEL_KEY, level);
  } catch {
    // Private mode: the level lasts for this song only.
  }
}

interface Scored {
  note: Note;
  line: number;
  weight: number;
  hitMs: number;
}

const counts = (note: Note) => note.kind !== "freestyle" && note.durationMs > 0;
const isRap = (note: Note) => note.kind === "rap" || note.kind === "rapGolden";
const isGolden = (note: Note) => note.kind === "golden" || note.kind === "rapGolden";

/** Does `midi` (what was sung) count for `note` on this level? */
export function hits(note: Note, midi: number | null, level: KaraokeLevel = "normal"): boolean {
  if (midi === null || !counts(note)) return false;
  if (isRap(note)) return true;
  const off = Math.abs(pitchClassDistance(midi, note.pitch + ULTRASTAR_C4));
  return off <= LEVEL_TOLERANCE[level];
}

/**
 * Scores one singer against one voice of an UltraStar song, from pitch samples taken while
 * they sing. Each note earns its share of 9 000 points by how much of it was sung on pitch
 * (golden notes count double); each line earns a bonus from 1 000 when most of it was hit.
 */
export class KaraokeScorer {
  private readonly notes: Scored[];
  private readonly totalWeight: number;
  private readonly lineCount: number;
  private readonly level: KaraokeLevel;

  constructor(voice: Voice, level: KaraokeLevel = "normal") {
    this.level = level;
    this.notes = voice.lines.flatMap((line, index) =>
      line.notes.filter(counts).map((note) => ({
        note,
        line: index,
        weight: note.durationMs * (isGolden(note) ? 2 : 1),
        hitMs: 0,
      })),
    );
    this.notes.sort((a, b) => a.note.startMs - b.note.startMs);
    this.totalWeight = this.notes.reduce((sum, n) => sum + n.weight, 0);
    this.lineCount = new Set(this.notes.map((n) => n.line)).size;
  }

  /** The scored note sounding at `ms`, if any. */
  noteAt(ms: number): Note | null {
    return this.find(ms)?.note ?? null;
  }

  private find(ms: number): Scored | undefined {
    let low = 0;
    let high = this.notes.length - 1;
    while (low <= high) {
      const mid = (low + high) >> 1;
      const n = this.notes[mid];
      if (ms < n.note.startMs) high = mid - 1;
      else if (ms >= n.note.startMs + n.note.durationMs) low = mid + 1;
      else return n;
    }
    return undefined;
  }

  /**
   * One pitch sample: the singer sang `midi` (null = silence or no clear pitch) at song time
   * `ms`, standing for `spanMs` of singing. True when it hit a note.
   */
  add(ms: number, midi: number | null, spanMs: number): boolean {
    const scored = this.find(ms);
    if (!scored || !hits(scored.note, midi, this.level)) return false;
    scored.hitMs = Math.min(scored.note.durationMs, scored.hitMs + spanMs);
    return true;
  }

  /** Points so far, rounded to tens like UltraStar (0–10 000). */
  score(): number {
    if (this.totalWeight === 0) return 0;
    let notes = 0;
    const lines = new Map<number, { hit: number; length: number }>();
    for (const n of this.notes) {
      const part = n.hitMs / n.note.durationMs;
      notes += n.weight * part;
      const line = lines.get(n.line) ?? { hit: 0, length: 0 };
      line.hit += n.hitMs;
      line.length += n.note.durationMs;
      lines.set(n.line, line);
    }
    let bonus = 0;
    for (const line of lines.values()) {
      // Nothing for less than half a line, the full share from 90 %.
      const ratio = line.length > 0 ? line.hit / line.length : 0;
      bonus += Math.max(0, Math.min(1, (ratio - 0.5) / 0.4));
    }
    const total =
      (NOTE_POINTS * notes) / this.totalWeight +
      (this.lineCount > 0 ? (LINE_POINTS * bonus) / this.lineCount : 0);
    return Math.round(total / 10) * 10;
  }

  reset() {
    for (const n of this.notes) n.hitMs = 0;
  }
}

/** A few words for a final score. */
export function rating(score: number): string {
  if (score >= 9000) return "Superstar!";
  if (score >= 7500) return "Brilliant";
  if (score >= 6000) return "Great";
  if (score >= 4000) return "Good";
  if (score >= 2000) return "Not bad";
  return "Keep practising";
}

/**
 * Where to draw a sung pitch next to `targetMidi`: the same pitch class in the octave closest
 * to the target, so a low or high voice lines up with the bars.
 */
export function shownPitch(midi: number, targetMidi: number): number {
  return targetMidi + pitchClassDistance(midi, targetMidi);
}
