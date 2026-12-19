/**
 * Singing pitch from a short block of microphone samples, with the YIN method (de Cheveigné &
 * Kawahara, 2002): the lag at which the signal best repeats itself is its period. Runs on the
 * singer's own device; only the result (a MIDI note number) is used for scoring.
 */

export interface Pitch {
  hz: number;
  /** 0–1: how clearly periodic the block is (1 = a pure tone). */
  clarity: number;
}

export interface PitchOptions {
  minHz?: number;
  maxHz?: number;
  /** Lower finds more pitches but also more noise; 0.1–0.2 suits a voice. */
  threshold?: number;
  /** Blocks quieter than this RMS level count as silence. */
  minRms?: number;
}

/** The block's pitch, or null for silence, noise or a range a voice does not reach. */
export function detectPitch(
  block: Float32Array,
  sampleRate: number,
  { minHz = 70, maxHz = 1100, threshold = 0.15, minRms = 0.01 }: PitchOptions = {},
): Pitch | null {
  const n = block.length;
  let energy = 0;
  for (let i = 0; i < n; i++) energy += block[i] * block[i];
  if (Math.sqrt(energy / n) < minRms) return null;

  const maxTau = Math.min(Math.floor(sampleRate / minHz), Math.floor(n / 2));
  const minTau = Math.max(2, Math.floor(sampleRate / maxHz));
  if (maxTau <= minTau) return null;
  const width = n - maxTau;

  // Difference function, then its cumulative mean normalised form.
  const d = new Float32Array(maxTau + 1);
  for (let tau = 1; tau <= maxTau; tau++) {
    let sum = 0;
    for (let i = 0; i < width; i++) {
      const diff = block[i] - block[i + tau];
      sum += diff * diff;
    }
    d[tau] = sum;
  }
  const cmnd = new Float32Array(maxTau + 1);
  cmnd[0] = 1;
  let running = 0;
  for (let tau = 1; tau <= maxTau; tau++) {
    running += d[tau];
    cmnd[tau] = running > 0 ? (d[tau] * tau) / running : 1;
  }

  let tau = -1;
  for (let t = minTau; t <= maxTau; t++) {
    if (cmnd[t] < threshold) {
      while (t + 1 <= maxTau && cmnd[t + 1] < cmnd[t]) t++;
      tau = t;
      break;
    }
  }
  if (tau < 0) return null;

  // Parabolic interpolation around the minimum for a finer period.
  let better = tau;
  if (tau > 1 && tau < maxTau) {
    const a = cmnd[tau - 1];
    const b = cmnd[tau];
    const c = cmnd[tau + 1];
    const denominator = a + c - 2 * b;
    if (denominator !== 0) better = tau + (a - c) / (2 * denominator);
  }
  return { hz: sampleRate / better, clarity: Math.max(0, Math.min(1, 1 - cmnd[tau])) };
}

/** MIDI note number (69 = A4 = 440 Hz), with cents as the fraction. */
export function hzToMidi(hz: number): number {
  return 69 + 12 * Math.log2(hz / 440);
}

/** Semitones from `sung` to the nearest octave of `target` (−6 to +6). */
export function pitchClassDistance(sung: number, target: number): number {
  const diff = (((sung - target) % 12) + 12) % 12;
  return diff > 6 ? diff - 12 : diff;
}
