import { createEffect, createSignal, onCleanup } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";

export type StemStatus = components["schemas"]["StemStatus"];

/** A track (its id) or a video from a site (its song key, `youtube:<id>`, karaoke K7 Y5). */
export type StemTarget = number | string;

/** The server's state for `target`. */
async function fetchStatus(target: StemTarget) {
  return typeof target === "number"
    ? client.GET("/api/v1/items/{id}/karaoke/stems", { params: { path: { id: target } } })
    : client.GET("/api/v1/online/songs/{key}/karaoke/stems", { params: { path: { key: target } } });
}

/** Asks the server to separate `target`. */
async function postSeparate(target: StemTarget, model?: "fast" | "best") {
  return typeof target === "number"
    ? client.POST("/api/v1/items/{id}/karaoke/stems", {
        params: { path: { id: target }, query: { model } },
      })
    : client.POST("/api/v1/online/songs/{key}/karaoke/stems", {
        params: { path: { key: target }, query: { model } },
      });
}

/**
 * Karaoke K6 for the playing track (or K7 Y5 for a video): whether the server has separated its
 * singer, with a check every three seconds while a separation is queued or running.
 */
export function useStems(itemId: () => StemTarget | null) {
  const [status, setStatus] = createSignal<StemStatus | null>(null);
  let timer: number | undefined;
  let asked = 0;
  const stopPolling = () => {
    if (timer !== undefined) window.clearTimeout(timer);
    timer = undefined;
  };
  const load = async (id: StemTarget, turn: number) => {
    const result = await fetchStatus(id);
    if (turn !== asked) return;
    const data = result.data ?? null;
    setStatus(data);
    stopPolling();
    if (data && (data.state === "queued" || data.state === "running"))
      timer = window.setTimeout(() => void load(id, turn), 3000);
  };
  createEffect(() => {
    const id = itemId();
    asked += 1;
    stopPolling();
    setStatus(null);
    if (id !== null) void load(id, asked);
  });
  onCleanup(stopPolling);

  /** Ask the server to separate the track (admins), again with `model` when given; the reason when it would not. */
  const separate = async (model?: "fast" | "best"): Promise<string> => {
    const id = itemId();
    if (id === null) return "";
    const result = await postSeparate(id, model);
    if (result.data) setStatus(result.data);
    asked += 1;
    void load(id, asked);
    return result.data ? "" : apiErrorMessage(result.error, "Could not separate the voice.");
  };
  // The earlier result still plays while the song is made again.
  const ready = () => status()?.state === "ready" || Boolean(status()?.model);
  /** Asks for the state again: something else had the voice separated. */
  const reload = () => {
    const id = itemId();
    asked += 1;
    if (id !== null) void load(id, asked);
  };
  return { status, ready, separate, reload };
}

/**
 * The button text for a separation that is not ready, or null when there is nothing to show.
 * "Make karaoke file" separates the voice too, so only one of the two buttons is shown.
 */
export function stemsLabel(status: StemStatus | null, canMakeFile = false): string | null {
  if (!status || canMakeFile) return null;
  if (status.state === "queued") return "Separating the voice…";
  if (status.state === "running")
    return `Separating the voice… ${Math.round((status.progress ?? 0) * 100)} %`;
  if (status.canSeparate && status.state === "failed") return "Try separating the voice again";
  if (status.canSeparate && status.state === "none") return "Make backing track (AI)";
  return null;
}

/** Whether the song can be made again with the best model now. */
export function canImprove(status: StemStatus | null): boolean {
  return status?.state === "ready" && status.canImprove === true;
}
