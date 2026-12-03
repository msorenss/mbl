/**
 * The operating system's media controls (Windows' media overlay and keyboard media keys, Android's
 * notification, Chrome's media hub) through the Media Session API. Without it they show only the
 * page title and no artwork.
 */

export interface MediaSessionInfo {
  title: string;
  /** Second line, e.g. "S2 · E5" or the artist. */
  subtitle?: string;
  /** Third line, e.g. the show or album. */
  album?: string;
  /** Same-origin or absolute image URL. */
  artworkUrl?: string;
}

export interface MediaSessionControls {
  play: () => void;
  pause: () => void;
  seekBy: (seconds: number) => void;
  seekTo: (seconds: number) => void;
  stop?: () => void;
  next?: () => void;
  previous?: () => void;
}

type Action = MediaSessionAction;

function session(): MediaSession | null {
  return typeof navigator !== "undefined" && "mediaSession" in navigator
    ? navigator.mediaSession
    : null;
}

/** Whether this browser has system media controls to fill in. */
export function hasMediaSession(): boolean {
  return session() !== null;
}

/** Shows `info` in the system media controls. Safe to call where the API does not exist. */
export function setMediaSessionInfo(info: MediaSessionInfo): void {
  const media = session();
  if (!media || typeof MediaMetadata === "undefined") return;
  try {
    media.metadata = new MediaMetadata({
      title: info.title,
      artist: info.subtitle ?? "",
      album: info.album ?? "",
      artwork: info.artworkUrl ? [{ src: info.artworkUrl, sizes: "480x720" }] : [],
    });
  } catch {
    // An odd artwork URL must not stop playback.
  }
}

/**
 * Connects the system controls to the player. Returns a function that disconnects them and
 * clears the shown title.
 */
export function connectMediaSession(controls: MediaSessionControls): () => void {
  const media = session();
  if (!media) return () => {};

  const handlers: Array<[Action, MediaSessionActionHandler | null]> = [
    ["play", () => controls.play()],
    ["pause", () => controls.pause()],
    ["seekbackward", (d) => controls.seekBy(-(d.seekOffset ?? 10))],
    ["seekforward", (d) => controls.seekBy(d.seekOffset ?? 10)],
    [
      "seekto",
      (d) => {
        if (typeof d.seekTime === "number") controls.seekTo(d.seekTime);
      },
    ],
    ["stop", controls.stop ? () => controls.stop?.() : null],
    ["nexttrack", controls.next ? () => controls.next?.() : null],
    ["previoustrack", controls.previous ? () => controls.previous?.() : null],
  ];
  const set = (action: Action, handler: MediaSessionActionHandler | null) => {
    try {
      media.setActionHandler(action, handler);
    } catch {
      // The browser does not know this action.
    }
  };
  for (const [action, handler] of handlers) set(action, handler);

  return () => {
    for (const [action] of handlers) set(action, null);
    try {
      media.metadata = null;
      media.playbackState = "none";
    } catch {}
  };
}

/** Keeps the system's progress bar in step. Ignores durations that are not known yet. */
export function setMediaSessionPosition(
  duration: number,
  position: number,
  playbackRate: number,
  playing: boolean,
): void {
  const media = session();
  if (!media) return;
  try {
    media.playbackState = playing ? "playing" : "paused";
    if (Number.isFinite(duration) && duration > 0 && playbackRate > 0) {
      media.setPositionState({
        duration,
        playbackRate,
        position: Math.min(Math.max(0, position), duration),
      });
    }
  } catch {}
}
