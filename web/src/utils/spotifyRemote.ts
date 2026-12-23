import { type Accessor, createEffect, createSignal, onCleanup } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";

export type SpotifyState = components["schemas"]["SpotifyPlayerState"];
export type SpotifyDevice = components["schemas"]["SpotifyDevice"];
export type SpotifyCommand = components["schemas"]["SpotifyCommand"];

const POLL_MS = 5_000;
/** After Spotify said it is asked too often. */
const BACK_OFF_MS = 60_000;
/** Spotify needs a moment before it tells of a change. */
const SETTLE_MS = 600;

/** How far a song has come `sinceMs` after `state` was read. */
export function positionAt(state: SpotifyState, sinceMs: number): number {
  const at = state.progressMs + (state.playing ? Math.max(0, sinceMs) : 0);
  return Math.min(at, state.item?.durationMs ?? at);
}

/** When to read again: soon after the song ends, otherwise at a calm pace. */
export function nextReadIn(state: SpotifyState | undefined): number {
  const length = state?.playing ? state.item?.durationMs : undefined;
  if (!state || !length) return POLL_MS;
  return Math.min(POLL_MS, Math.max(SETTLE_MS, length - state.progressMs + SETTLE_MS));
}

/** What Spotify plays for the person, read while `on` and the page is in view. */
export function createSpotifyRemote(on: Accessor<boolean>) {
  const [state, setState] = createSignal<SpotifyState>();
  const [devices, setDevices] = createSignal<SpotifyDevice[]>([]);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [position, setPosition] = createSignal(0);
  let timer: number | undefined;
  let readAt = 0;
  /** The error shown is about reading; one about a press stays until the next press. */
  let readFailed = false;
  /** Counts reads and commands, so a late answer does not undo a newer one. */
  let turn = 0;

  const schedule = (ms: number) => {
    window.clearTimeout(timer);
    if (on()) timer = window.setTimeout(() => void read(), ms);
  };
  const read = async () => {
    if (!on() || document.hidden) return;
    const mine = ++turn;
    const res = await client.GET("/api/v1/users/me/spotify/player").catch(() => undefined);
    if (mine !== turn || !on()) return;
    if (res?.data) {
      readAt = performance.now();
      setState(res.data);
      setPosition(positionAt(res.data, 0));
      if (readFailed) setError("");
      readFailed = false;
      schedule(nextReadIn(res.data));
      return;
    }
    readFailed = true;
    setError(apiErrorMessage(res?.error, "Could not read from Spotify; try again in a moment."));
    schedule(res?.response.status === 429 ? BACK_OFF_MS : POLL_MS * 3);
  };
  const readDevices = async () => {
    if (!on()) return;
    const res = await client.GET("/api/v1/users/me/spotify/player/devices").catch(() => undefined);
    if (res?.data) setDevices(res.data);
  };
  /** Sends one press; true when Spotify took it. */
  const send = async (command: SpotifyCommand): Promise<boolean> => {
    setBusy(true);
    setError("");
    readFailed = false;
    turn++;
    const res = await client
      .POST("/api/v1/users/me/spotify/player", { body: command })
      .catch(() => undefined);
    setBusy(false);
    const taken = !!res?.response.ok;
    if (taken) schedule(SETTLE_MS);
    else {
      setError(apiErrorMessage(res?.error, "Could not reach Spotify; try again in a moment."));
      schedule(POLL_MS);
    }
    return taken;
  };

  const onVisible = () => {
    if (!document.hidden) schedule(0);
  };
  document.addEventListener("visibilitychange", onVisible);
  const ticker = window.setInterval(() => {
    const now = state();
    if (now?.playing) setPosition(positionAt(now, performance.now() - readAt));
  }, 1000);
  createEffect(() => {
    if (on()) {
      void read();
      void readDevices();
      return;
    }
    turn++;
    window.clearTimeout(timer);
    setState(undefined);
    setDevices([]);
  });
  onCleanup(() => {
    turn++;
    window.clearTimeout(timer);
    window.clearInterval(ticker);
    document.removeEventListener("visibilitychange", onVisible);
  });

  return { state, devices, error, busy, position, send, readDevices, refresh: () => schedule(0) };
}

export type SpotifyRemoteControl = ReturnType<typeof createSpotifyRemote>;
