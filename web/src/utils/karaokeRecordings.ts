import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";

export type KaraokeRecording = components["schemas"]["KaraokeRecording"];

/** Sends a recording to the server; the answer is what went wrong, or null when it is saved. */
export async function saveRecording(taken: {
  itemId: number;
  songKey?: string;
  sound: Blob;
  startMs: number;
  durationMs: number;
  withMusic: boolean;
  /** Semitones the song played above its own key. */
  key?: number;
  score?: number;
}): Promise<string | null> {
  const { sound, itemId, songKey, ...rest } = taken;
  const res = await client
    .POST("/api/v1/karaoke/recordings", {
      params: { query: { ...rest, ...(songKey ? { songKey } : { itemId }) } },
      headers: { "Content-Type": sound.type },
      body: sound as never,
      bodySerializer: (body: unknown) => body as BodyInit,
    })
    .catch(() => undefined);
  if (res?.data) return null;
  const code = (res?.error as { error?: { code?: string } } | undefined)?.error?.code;
  if (code === "recordings_full")
    return "There is no room left for your recordings. Delete some, then try again.";
  if (code === "recording_too_large") return "The recording is too long to be saved.";
  return apiErrorMessage(res?.error, "The recording could not be saved.");
}

/** Where a recording is played from: as AAC when this browser does not play its own type. */
export function recordingUrl(recording: KaraokeRecording, download = false): string {
  const plays = document.createElement("audio").canPlayType(recording.mimeType) !== "";
  const query = [download ? "download=1" : "", plays && !download ? "" : "format=m4a"]
    .filter(Boolean)
    .join("&");
  return `/api/v1/karaoke/recordings/${recording.id}/audio${query ? `?${query}` : ""}`;
}
