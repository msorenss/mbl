/**
 * Automatic quality when the stream itself cannot adapt: a file played as it is, or a
 * conversion with one level only. When playback keeps stalling, the player asks the server
 * for a lower bit rate, one step at a time.
 */

/** Limits tried in turn, in bit/s. */
export const AUTO_STEPS = [20_000_000, 12_000_000, 8_000_000, 4_000_000, 2_000_000, 1_000_000];

/** The next lower limit for a stream of `currentBps` (unknown: 8 Mbit/s), or null at the floor. */
export function lowerCap(currentBps: number | null | undefined): number | null {
  if (!currentBps || !Number.isFinite(currentBps) || currentBps <= 0) return 8_000_000;
  return AUTO_STEPS.find((step) => step <= currentBps * 0.8) ?? null;
}

export interface StallWatchOptions {
  /** Stalls this close to a start, seek or quality change do not count (ms). */
  graceMs?: number;
  /** This many stalls within `windowMs` mean the stream is too heavy. */
  stalls?: number;
  windowMs?: number;
  /** One stall this long is enough (ms). */
  longStallMs?: number;
}

/** Counts stalls during playback and says when to ask for less. */
export class StallWatch {
  private readonly grace: number;
  private readonly needed: number;
  private readonly window: number;
  private readonly long: number;
  private quietUntil = 0;
  private stalledAt: number | null = null;
  private stalls: number[] = [];

  constructor(options: StallWatchOptions = {}, now = Date.now()) {
    this.grace = options.graceMs ?? 15_000;
    this.needed = options.stalls ?? 3;
    this.window = options.windowMs ?? 90_000;
    this.long = options.longStallMs ?? 8_000;
    this.quietUntil = now + this.grace;
  }

  /** A start, seek or quality change: the stalls that follow are expected. */
  reset(now = Date.now()) {
    this.quietUntil = now + this.grace;
    this.stalledAt = null;
    this.stalls = [];
  }

  /** Playback stopped to wait for data. */
  stalled(now = Date.now()) {
    if (now < this.quietUntil || this.stalledAt !== null) return;
    this.stalledAt = now;
  }

  /** Playback goes on. Returns true when the stalls so far call for a lower quality. */
  resumed(now = Date.now()): boolean {
    if (this.stalledAt === null) return false;
    const length = now - this.stalledAt;
    this.stalledAt = null;
    if (length < 400) return false;
    this.stalls = [...this.stalls.filter((at) => now - at < this.window), now];
    return this.stalls.length >= this.needed || length >= this.long;
  }

  /** While still stalled: true once the stall has lasted long enough on its own. */
  stillStalled(now = Date.now()): boolean {
    return this.stalledAt !== null && now - this.stalledAt >= this.long;
  }
}
