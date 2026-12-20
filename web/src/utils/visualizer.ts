/** The music visualiser's choices and the arithmetic behind its pictures (no drawing here). */

export type VisualizerStyle = "off" | "rings" | "bars" | "wave";

/** In the order the player offers them; "off" first. */
export const VISUALIZER_STYLES: readonly VisualizerStyle[] = ["off", "rings", "bars", "wave"];

export const VISUALIZER_LABELS: Record<VisualizerStyle, string> = {
  off: "Off",
  rings: "Rings",
  bars: "Bars",
  wave: "Wave",
};

const KEY = "mbl.visualizer";
/** Video players (WebTV, Live TV) keep their own choice: a picture over a film is a choice of its own. */
export const VIDEO_KEY = "mbl.visualizer.video";

/** The viewer's last choice on this device ("off" until one is made). */
export function visualizerStyle(key = KEY): VisualizerStyle {
  try {
    const saved = localStorage.getItem(key);
    return VISUALIZER_STYLES.includes(saved as VisualizerStyle)
      ? (saved as VisualizerStyle)
      : "off";
  } catch {
    return "off";
  }
}

export function setVisualizerStyle(style: VisualizerStyle, key = KEY) {
  try {
    localStorage.setItem(key, style);
  } catch {
    // Private mode: the choice lasts for this player only.
  }
}

/** The next style for a key press: off → rings → bars → wave → off. */
export function nextVisualizerStyle(style: VisualizerStyle): VisualizerStyle {
  const i = VISUALIZER_STYLES.indexOf(style);
  return VISUALIZER_STYLES[(i + 1) % VISUALIZER_STYLES.length];
}

/**
 * Averages an analyser's frequency bins (0–255 each) into `bands` levels from 0 to 1, spaced
 * by octave so the bass gets as many bands as the treble does. Bins above `maxHz` are left
 * out: little music lives there and the picture would sit still.
 */
export function bandLevels(
  bins: ArrayLike<number>,
  bands: number,
  sampleRate: number,
  minHz = 40,
  maxHz = 16000,
): number[] {
  const binHz = sampleRate / 2 / bins.length;
  const top = Math.min(maxHz, sampleRate / 2);
  const out: number[] = [];
  for (let b = 0; b < bands; b++) {
    const lo = minHz * (top / minHz) ** (b / bands);
    const hi = minHz * (top / minHz) ** ((b + 1) / bands);
    const from = Math.min(bins.length - 1, Math.floor(lo / binHz));
    const to = Math.min(bins.length, Math.max(from + 1, Math.ceil(hi / binHz)));
    let sum = 0;
    for (let i = from; i < to; i++) sum += bins[i];
    out.push(sum / (to - from) / 255);
  }
  return out;
}

/** Moves each level towards the new one: fast up (`attack`), slower down (`release`). */
export function easeLevels(prev: number[], next: number[], attack = 0.6, release = 0.12) {
  return next.map((v, i) => {
    const p = prev[i] ?? 0;
    return p + (v - p) * (v > p ? attack : release);
  });
}

/**
 * Finds beats from the bass level: a beat is a level clearly above its recent average, at
 * most about four times a second (so a long bass note counts once).
 */
export class BeatDetector {
  private average = 0;
  private lastBeat = -Infinity;

  private readonly ratio: number;
  private readonly gapMs: number;

  constructor(ratio = 1.35, gapMs = 240) {
    this.ratio = ratio;
    this.gapMs = gapMs;
  }

  /** Feed the bass level (0–1) and the time; true on a beat. */
  feed(bass: number, nowMs: number): boolean {
    const beat =
      bass > 0.25 && bass > this.average * this.ratio && nowMs - this.lastBeat >= this.gapMs;
    this.average = this.average * 0.95 + bass * 0.05;
    if (beat) this.lastBeat = nowMs;
    return beat;
  }
}

/**
 * Whether Web Audio may read a stream: only MBL's own (same origin). A media element from
 * another site without CORS would play silence once its sound goes through Web Audio.
 */
export function canVisualize(src: string | undefined, origin = location.origin): boolean {
  if (!src) return false;
  try {
    return new URL(src, origin).origin === origin;
  } catch {
    return false;
  }
}
