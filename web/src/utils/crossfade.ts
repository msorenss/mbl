/**
 * Crossfade between music tracks. The player is replaced for every track, so the end of the
 * old track keeps playing in a detached copy (a "tail") that fades out while the next track
 * starts and fades in. Only files played as they are (not HLS) can be copied; tracks that
 * follow each other on one album play without a fade, so live and gapless albums stay whole.
 */

const KEY = "mbl.crossfade";
export const CROSSFADE_CHOICES = [0, 2, 4, 6, 8, 12];

export function crossfadeSeconds(): number {
  try {
    const value = Number(localStorage.getItem(KEY));
    return CROSSFADE_CHOICES.includes(value) ? value : 0;
  } catch {
    return 0;
  }
}

export function setCrossfadeSeconds(seconds: number): void {
  try {
    localStorage.setItem(KEY, String(CROSSFADE_CHOICES.includes(seconds) ? seconds : 0));
  } catch {
    // Private mode: the choice lasts for this page.
  }
}

export interface QueueEntry {
  itemId: number;
  albumId?: number;
}

/** Whether to fade from `current` into `next`. */
export function shouldCrossfade(
  seconds: number,
  current: QueueEntry | null | undefined,
  next: QueueEntry | null | undefined,
  durationSecs: number,
): boolean {
  if (seconds <= 0 || !current || !next) return false;
  if (current.albumId !== undefined && current.albumId === next.albumId) return false;
  return durationSecs > seconds * 3;
}

/** Whether the element plays a file that a second element can open at the same place. */
export function canCopy(src: string): boolean {
  if (!src || src.startsWith("blob:")) return false;
  try {
    const url = new URL(src, window.location.href);
    return !url.pathname.endsWith(".m3u8");
  } catch {
    return false;
  }
}

/** Volume along a fade: equal-power, so the sum stays about as loud. */
export function fadeGain(progress: number, fadingIn: boolean): number {
  const p = Math.min(1, Math.max(0, progress));
  return fadingIn ? Math.sin((p * Math.PI) / 2) : Math.cos((p * Math.PI) / 2);
}

let tail: HTMLAudioElement | null = null;
let tailTimer: ReturnType<typeof setInterval> | null = null;
let pendingFadeIn: number | null = null;

/** Stops a fading tail at once (the listener stopped or closed the player). */
export function stopTail(): void {
  if (tailTimer) clearInterval(tailTimer);
  tailTimer = null;
  if (tail) {
    tail.pause();
    tail.removeAttribute("src");
    tail.load();
  }
  tail = null;
}

/**
 * Continues `el` in a detached copy that fades out over the rest of the track. Resolves true
 * once the copy plays (the caller then moves to the next track), false when it could not.
 */
export async function startTail(
  el: HTMLMediaElement,
  seconds: number,
  makeAudio: (src: string) => HTMLAudioElement = (src) => new Audio(src),
): Promise<boolean> {
  if (!canCopy(el.currentSrc)) return false;
  stopTail();
  const copy = makeAudio(el.currentSrc);
  copy.preload = "auto";
  copy.muted = el.muted;
  copy.volume = el.volume;
  copy.playbackRate = el.playbackRate;
  const startVolume = el.volume;
  const ok = await new Promise<boolean>((resolve) => {
    const timer = setTimeout(() => resolve(false), 1500);
    copy.addEventListener(
      "playing",
      () => {
        clearTimeout(timer);
        resolve(true);
      },
      { once: true },
    );
    copy.addEventListener(
      "error",
      () => {
        clearTimeout(timer);
        resolve(false);
      },
      { once: true },
    );
    copy.currentTime = el.currentTime;
    copy.play().catch(() => {
      clearTimeout(timer);
      resolve(false);
    });
  });
  if (!ok) {
    copy.pause();
    return false;
  }
  // Keep the copy in step with where the original was, then silence the original.
  if (Math.abs(copy.currentTime - el.currentTime) > 0.25) copy.currentTime = el.currentTime;
  el.muted = true;
  tail = copy;
  pendingFadeIn = seconds;
  const started = Date.now();
  tailTimer = setInterval(() => {
    const progress = (Date.now() - started) / (seconds * 1000);
    if (progress >= 1 || copy.ended) {
      stopTail();
      return;
    }
    copy.volume = startVolume * fadeGain(progress, false);
  }, 50);
  copy.addEventListener("ended", () => {
    if (tail === copy) stopTail();
  });
  return true;
}

/** The fade-in the next track should use, once; null when it starts normally. */
export function takeFadeIn(): number | null {
  const seconds = pendingFadeIn;
  pendingFadeIn = null;
  return seconds;
}

/**
 * Raises `el`'s volume to `target()` over `seconds`. Stops early when the listener changes
 * the volume (the target moves). Returns a function that stops the fade.
 */
export function fadeIn(el: HTMLMediaElement, seconds: number, target: () => number): () => void {
  const goal = target();
  const started = Date.now();
  el.volume = 0;
  const timer = setInterval(() => {
    const progress = (Date.now() - started) / (seconds * 1000);
    if (progress >= 1 || target() !== goal) {
      clearInterval(timer);
      el.volume = target();
      return;
    }
    el.volume = goal * fadeGain(progress, true);
  }, 50);
  return () => {
    clearInterval(timer);
    el.volume = target();
  };
}
