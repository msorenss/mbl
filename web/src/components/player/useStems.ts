import { createEffect, createSignal, onCleanup } from "solid-js";
import client from "../../api/client";
import type { components } from "../../api/schema";

export type StemStatus = components["schemas"]["StemStatus"];

/**
 * Karaoke K6 for the playing track: whether HTDemucs has separated its singer, with a check
 * every three seconds while a separation is queued or running.
 */
export function useStems(itemId: () => number | null) {
  const [status, setStatus] = createSignal<StemStatus | null>(null);
  let timer: number | undefined;
  let asked = 0;
  const stopPolling = () => {
    if (timer !== undefined) window.clearTimeout(timer);
    timer = undefined;
  };
  const load = async (id: number, turn: number) => {
    const result = await client.GET("/api/v1/items/{id}/karaoke/stems", {
      params: { path: { id } },
    });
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

  /** Ask the server to separate the track (admins). */
  const separate = async () => {
    const id = itemId();
    if (id === null) return;
    const result = await client.POST("/api/v1/items/{id}/karaoke/stems", {
      params: { path: { id } },
    });
    if (result.data) setStatus(result.data);
    asked += 1;
    void load(id, asked);
  };
  const ready = () => status()?.state === "ready";
  return { status, ready, separate };
}

/** The button text for a separation that is not ready, or null when there is nothing to show. */
export function stemsLabel(status: StemStatus | null): string | null {
  if (!status) return null;
  if (status.state === "queued") return "Separating the voice…";
  if (status.state === "running")
    return `Separating the voice… ${Math.round((status.progress ?? 0) * 100)} %`;
  if (status.canSeparate && status.state === "failed") return "Try separating the voice again";
  if (status.canSeparate && status.state === "none") return "Separate the voice (AI)";
  return null;
}
