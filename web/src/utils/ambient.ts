/** Ambient light: a soft glow behind a video, in the colours of its picture. */

/** "sound": the glow also gets stronger and weaker with the sound. */
export type AmbientMode = "off" | "glow" | "sound";

/** In the order the players offer them; "off" first. */
export const AMBIENT_MODES: readonly AmbientMode[] = ["off", "glow", "sound"];

export const AMBIENT_LABELS: Record<AmbientMode, string> = {
  off: "Off",
  glow: "Soft glow",
  sound: "Glow that follows the sound",
};

const KEY = "mbl.ambient";

/** The viewer's last choice on this device ("off" until one is made). */
export function ambientMode(): AmbientMode {
  try {
    const saved = localStorage.getItem(KEY) as AmbientMode;
    return AMBIENT_MODES.includes(saved) ? saved : "off";
  } catch {
    return "off";
  }
}

export function setAmbientMode(mode: AmbientMode) {
  try {
    localStorage.setItem(KEY, mode);
  } catch {
    // Private mode: the choice lasts for this player only.
  }
}

/** The glow's strength without sound. */
export const STEADY = 0.75;

/** The next strength (0–1) for a loudness (0–1): it moves gently, and never goes dark. */
export function glowStrength(previous: number, loudness: number): number {
  const target = 0.5 + 0.5 * Math.min(1, Math.max(0, loudness) * 1.6);
  return previous + (target - previous) * (target > previous ? 0.35 : 0.12);
}

/** How loud an analyser's frequency bins (0–255 each) are together, 0–1; bass counts most. */
export function loudness(bins: ArrayLike<number>): number {
  const count = Math.max(1, Math.floor(bins.length / 8));
  let sum = 0;
  for (let i = 0; i < count && i < bins.length; i++) sum += bins[i];
  return sum / count / 255;
}
