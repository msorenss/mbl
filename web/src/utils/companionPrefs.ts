import type { components } from "../api/schema";

export type CompanionMode = components["schemas"]["CompanionMode"];
export type CompanionFrequency = components["schemas"]["CompanionFrequency"];

/** The viewer's companion choices, kept in this browser and sent when playback starts. */
export const MODE_KEY = "mbl.companion.mode";
export const FREQUENCY_KEY = "mbl.companion.frequency";

export const MODES: { value: CompanionMode; label: string }[] = [
  { value: "on", label: "Comments on" },
  { value: "replies", label: "Replies only" },
  { value: "off", label: "Comments off" },
];

export const FREQUENCIES: { value: CompanionFrequency; label: string }[] = [
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
];

export function storedMode(): CompanionMode {
  try {
    const value = localStorage.getItem(MODE_KEY);
    if (value === "on" || value === "replies" || value === "off") return value;
  } catch {}
  return "on";
}

export function storedFrequency(): CompanionFrequency {
  try {
    const value = localStorage.getItem(FREQUENCY_KEY);
    if (value === "low" || value === "medium" || value === "high") return value;
  } catch {}
  return "medium";
}

export function storePref(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {}
}

/** The viewer's own intervals in seconds; 0 (or nothing stored) means the preset's. */
export const COMMENT_SECS_KEY = "mbl.companion.commentSecs";
export const FRAME_SECS_KEY = "mbl.companion.frameSecs";
export const MIN_COMMENT_SECS = 30;
export const MIN_FRAME_SECS = 10;
export const MAX_INTERVAL_SECS = 24 * 3600;

/** A whole number of seconds within the limits, or 0 for "use the preset". */
export function clampSecs(value: number, min: number): number {
  if (!Number.isFinite(value) || value <= 0) return 0;
  return Math.min(MAX_INTERVAL_SECS, Math.max(min, Math.round(value)));
}

export function storedSecs(key: string, min: number): number {
  try {
    return clampSecs(Number(localStorage.getItem(key) ?? 0), min);
  } catch {
    return 0;
  }
}
