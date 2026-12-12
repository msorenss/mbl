import type { PlayRequest } from "../context/PlayerContext";
import client from "./client";
import type { components } from "./schema";

type ItemSummary = components["schemas"]["ItemSummary"];
export type MixInfo = components["schemas"]["MixInfo"];

/** Queue entries for tracks, with their album so crossfade can leave albums whole. */
export function toQueue(items: ItemSummary[]): PlayRequest[] {
  return items.map((t) => ({
    itemId: t.id,
    title: t.title,
    initialStartMs: 0,
    albumId: t.parentId ?? undefined,
  }));
}

/** Tracks that sound like a track, album or artist. `sonic` is false before analysis. */
export async function radioQueue(seed: number): Promise<{ queue: PlayRequest[]; sonic: boolean }> {
  const result = await client.GET("/api/v1/music/radio", {
    params: { query: { seed, limit: 50 } },
  });
  if (!result.data) throw new Error("Could not start the radio.");
  return { queue: toQueue(result.data.items), sonic: result.data.sonic };
}

export async function mixQueue(id: string): Promise<PlayRequest[]> {
  const result = await client.GET("/api/v1/music/mixes/{id}", {
    params: { path: { id }, query: { limit: 50 } },
  });
  if (!result.data) throw new Error("Could not start the mix.");
  return toQueue(result.data.items);
}
