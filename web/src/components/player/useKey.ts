import { createEffect, createSignal, on, onCleanup } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";
import type { StemTarget } from "./useStems";

type KeyTrack = components["schemas"]["KeyTrack"];

/** The furthest a song goes, up or down (the server's limit). */
export const MAX_KEY = 6;
/** Several presses in a row ask for the last key only. */
const SETTLE_MS = 400;
const POLL_MS = 1000;

/** Asks the server for the file; it is made when it is not there. */
async function askFor(target: StemTarget, track: KeyTrack, semitones: number) {
  const query = { semitones, track };
  return typeof target === "number"
    ? client.POST("/api/v1/items/{id}/karaoke/key", { params: { path: { id: target }, query } })
    : client.POST("/api/v1/online/songs/{key}/karaoke/key", {
        params: { path: { key: target }, query },
      });
}

function audioUrl(target: StemTarget, track: KeyTrack, semitones: number): string {
  const song =
    typeof target === "number" ? `items/${target}` : `online/songs/${encodeURIComponent(target)}`;
  return `/api/v1/${song}/karaoke/key/audio?semitones=${semitones}&track=${track}`;
}

/**
 * The song in another key. The server makes the file, and until it is there the song goes on in
 * the key it has: `wanted` is what was asked for, `playing` what is heard. Another song starts in
 * its own key; another `track` (the backing, or the song itself) keeps the key.
 */
export function useKey(target: () => StemTarget | null, track: () => KeyTrack) {
  const [wanted, setWanted] = createSignal(0);
  const [heard, setHeard] = createSignal<{
    semitones: number;
    track: KeyTrack;
    url: string;
  } | null>(null);
  const [making, setMaking] = createSignal(false);
  const [problem, setProblem] = createSignal("");
  let timer: number | undefined;
  let turn = 0;

  const cancel = () => {
    turn += 1;
    window.clearTimeout(timer);
    setMaking(false);
  };
  const poll = async (mine: number) => {
    const to = target();
    const of = track();
    const semitones = wanted();
    if (to === null) return;
    const result = await askFor(to, of, semitones).catch(() => undefined);
    if (mine !== turn) return;
    if (result?.data?.state === "making") {
      timer = window.setTimeout(() => void poll(mine), POLL_MS);
      return;
    }
    setMaking(false);
    if (result?.data?.state === "ready") {
      setHeard({ semitones, track: of, url: audioUrl(to, of, semitones) });
      return;
    }
    setWanted(heard()?.semitones ?? 0);
    setProblem(apiErrorMessage(result?.error, "Could not change the key."));
  };
  /** Gets what is wanted now, unless it is what plays. */
  const get = () => {
    cancel();
    setProblem("");
    const semitones = wanted();
    if (semitones === 0) {
      setHeard(null);
      return;
    }
    if (heard()?.semitones === semitones && heard()?.track === track()) return;
    setMaking(true);
    const mine = turn;
    timer = window.setTimeout(() => void poll(mine), SETTLE_MS);
  };
  createEffect(
    on(
      target,
      () => {
        setWanted(0);
        get();
      },
      { defer: true },
    ),
  );
  createEffect(on(track, get, { defer: true }));
  onCleanup(cancel);

  const change = (step: 1 | -1) => {
    if (target() === null) return;
    setWanted((k) => Math.max(-MAX_KEY, Math.min(MAX_KEY, k + step)));
    get();
  };
  const reset = () => {
    setWanted(0);
    get();
  };
  return {
    wanted,
    playing: () => heard()?.semitones ?? 0,
    making,
    problem,
    change,
    reset,
    url: () => heard()?.url ?? null,
    /** What `url` is made from; it can be behind the chosen track while a file is made. */
    track: () => heard()?.track ?? null,
  };
}

/** 3 → "+3", −3 with a real minus sign. */
export function keyText(semitones: number): string {
  return semitones > 0 ? `+${semitones}` : `−${-semitones}`;
}
