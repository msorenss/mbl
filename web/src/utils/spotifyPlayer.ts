import { type Accessor, createEffect, createSignal, onCleanup } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";

/** The parts of Spotify's Web Playback SDK that MBL uses. */
interface SdkState {
  paused: boolean;
  track_window?: { current_track?: { uri?: string } };
}
interface SdkPlayer {
  addListener(event: "ready" | "not_ready", cb: (e: { device_id: string }) => void): void;
  addListener(event: "player_state_changed", cb: (state: SdkState | null) => void): void;
  addListener(event: string, cb: (e: { message?: string }) => void): void;
  connect(): Promise<boolean>;
  disconnect(): void;
  activateElement?(): Promise<void>;
  pause(): Promise<void>;
  resume(): Promise<void>;
}
interface SdkOptions {
  name: string;
  getOAuthToken: (cb: (token: string) => void) => void;
  volume: number;
  enableMediaSession: boolean;
}
declare global {
  interface Window {
    Spotify?: { Player: new (options: SdkOptions) => SdkPlayer };
    onSpotifyWebPlaybackSDKReady?: () => void;
  }
}

const SDK_URL = "https://sdk.scdn.co/spotify-player.js";
const LOAD_MS = 20_000;
/** How long a refused connection may take to say why. */
const REASON_MS = 1_500;

let loading: Promise<void> | undefined;
/** Fetches Spotify's script, once, and only when someone asked to play here. */
function loadSdk(): Promise<void> {
  if (window.Spotify) return Promise.resolve();
  loading ??= new Promise<void>((resolve, reject) => {
    const script = document.createElement("script");
    const fail = () => {
      window.clearTimeout(timer);
      script.remove();
      loading = undefined;
      reject(new Error("Spotify's player could not be loaded. An ad blocker may be stopping it."));
    };
    const timer = window.setTimeout(fail, LOAD_MS);
    window.onSpotifyWebPlaybackSDKReady = () => {
      window.clearTimeout(timer);
      resolve();
    };
    script.src = SDK_URL;
    script.async = true;
    script.onerror = fail;
    document.head.appendChild(script);
  });
  return loading;
}

/** Something on the page other than Spotify makes a sound. */
function pageSounds(): boolean {
  return [...document.querySelectorAll<HTMLMediaElement>("audio, video")].some(
    (m) => !m.paused && !m.muted,
  );
}

const PROBLEMS: Record<string, string> = {
  initialization_error: "This browser cannot play Spotify.",
  authentication_error: "Connect Spotify again to play in this browser",
  account_error: "Spotify plays in the browser only for Premium subscribers.",
  playback_error: "Spotify could not play this song here.",
};

export interface SpotifyPlayerOptions {
  /** MBL's own player is open: Spotify's sound is never mixed with other sound. */
  occupied: Accessor<boolean>;
  /** Spotify's player is ready as this device. */
  onReady: (deviceId: string) => void;
  /** Another song, or paused or going on. */
  onChange: () => void;
}

/** Spotify's own player in this page, from a press until it is stopped or the page is left. */
export function createSpotifyPlayer(options: SpotifyPlayerOptions) {
  const [state, setState] = createSignal<"off" | "starting" | "on">("off");
  const [error, setError] = createSignal("");
  /** The browser wants one more press before it lets the sound out. */
  const [needsPress, setNeedsPress] = createSignal(false);
  let player: SdkPlayer | undefined;
  let seen = "";
  /** Counts starts and stops, so a slow start does not undo a stop. */
  let turn = 0;
  /** Spotify said the browser cannot play; it does not say so twice. */
  let unable = false;

  const stop = () => {
    turn++;
    player?.disconnect();
    player = undefined;
    seen = "";
    setNeedsPress(false);
    setState("off");
  };
  const giveWay = () => {
    void player?.pause();
    setError("Spotify was paused because MBL plays something else.");
  };
  const token = async (cb: (token: string) => void) => {
    const mine = turn;
    const res = await client
      .POST("/api/v1/users/me/spotify/player/token", {})
      .catch(() => undefined);
    if (mine !== turn) return;
    if (res?.data) {
      cb(res.data.token);
      return;
    }
    stop();
    setError(apiErrorMessage(res?.error, "Could not reach Spotify; try again in a moment."));
  };

  const start = async () => {
    if (state() !== "off") return;
    if (unable) {
      setError(PROBLEMS.initialization_error);
      return;
    }
    const mine = ++turn;
    setError("");
    setState("starting");
    try {
      await loadSdk();
    } catch (problem) {
      if (mine !== turn) return;
      setState("off");
      setError((problem as Error).message);
      return;
    }
    if (mine !== turn || !window.Spotify) return;
    const made = new window.Spotify.Player({
      name: "MBL",
      getOAuthToken: (cb) => void token(cb),
      volume: 0.5,
      enableMediaSession: true,
    });
    player = made;
    const current = () => player === made;
    made.addListener("ready", (e) => {
      if (!current()) return;
      setState("on");
      options.onReady(e.device_id);
    });
    made.addListener("not_ready", () => {
      if (current()) setState("starting");
    });
    made.addListener("player_state_changed", (now) => {
      if (!current() || !now) return;
      if (!now.paused) {
        setNeedsPress(false);
        if (options.occupied() || pageSounds()) giveWay();
        else setError("");
      }
      const next = `${now.paused} ${now.track_window?.current_track?.uri}`;
      if (next !== seen) options.onChange();
      seen = next;
    });
    made.addListener("autoplay_failed", () => {
      if (current()) setNeedsPress(true);
    });
    for (const [event, text] of Object.entries(PROBLEMS)) {
      made.addListener(event, () => {
        if (!current()) return;
        // A song that fails does not end the player.
        if (event === "initialization_error") unable = true;
        if (event !== "playback_error") stop();
        setError(text);
      });
    }
    // Phones want this from a press; where it comes too late, `autoplay_failed` asks for another.
    void made.activateElement?.()?.catch(() => undefined);
    const connected = await made.connect().catch(() => false);
    if (connected) return;
    await new Promise((resolve) => window.setTimeout(resolve, REASON_MS));
    if (current()) {
      stop();
      setError("Could not reach Spotify; try again in a moment.");
    }
  };
  const press = () => {
    setNeedsPress(false);
    void player?.activateElement?.()?.catch(() => undefined);
    void player?.resume();
  };

  createEffect(() => {
    if (options.occupied() && state() !== "off") giveWay();
  });
  const onPlay = (e: Event) => {
    const media = e.target;
    if (player && media instanceof HTMLMediaElement && !media.muted) giveWay();
  };
  document.addEventListener("play", onPlay, true);
  onCleanup(() => {
    document.removeEventListener("play", onPlay, true);
    stop();
  });

  return { state, error, needsPress, start, stop, press };
}
