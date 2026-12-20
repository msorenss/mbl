import client from "../api/client";
import { castMetadataFor } from "./castMetadata";
import { GUEST_HEADER } from "./karaokeRoom";

/** What a following device shows above the lyrics. */
export type FollowInfo = {
  itemId: number;
  title: string;
  artist?: string;
  album?: string;
  durationMs?: number;
  /** An image URL (an object URL for guests, which the page frees). */
  cover?: string;
};

/**
 * The song a room is on, seen as this device: a signed-in person reads it with their own
 * account; a guest through the room's guest routes (as the host).
 */
export async function loadFollowInfo(
  itemId: number,
  guestToken?: string,
): Promise<FollowInfo | null> {
  if (guestToken) {
    const headers = { [GUEST_HEADER]: guestToken };
    const res = await client.GET("/api/v1/karaoke/guest/info", { params: { header: headers } });
    if (!res.data) return null;
    let cover: string | undefined;
    try {
      const image = await fetch("/api/v1/karaoke/guest/cover", { headers });
      if (image.ok) cover = URL.createObjectURL(await image.blob());
    } catch {
      /* No cover: the page shows the title alone. */
    }
    return {
      itemId,
      title: res.data.title,
      artist: res.data.artist ?? undefined,
      album: res.data.album ?? undefined,
      durationMs: res.data.durationMs ?? undefined,
      cover,
    };
  }
  const res = await client.GET("/api/v1/items/{id}", { params: { path: { id: itemId } } });
  const item = res.data;
  if (!item) return null;
  const meta = await castMetadataFor(item).catch(
    () => ({}) as Awaited<ReturnType<typeof castMetadataFor>>,
  );
  const poster = [...(item.artwork ?? []), ...(item.inheritedArtwork ?? [])].find(
    (a) => a.kind === "poster",
  );
  return {
    itemId,
    title: item.title,
    artist: meta.artist,
    album: meta.album,
    durationMs: item.durationMs ?? undefined,
    cover: poster ? `/api/v1/images/${poster.id}?w=320` : undefined,
  };
}
