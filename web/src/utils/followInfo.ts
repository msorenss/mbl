import client from "../api/client";
import { castMetadataFor } from "./castMetadata";
import { GUEST_HEADER } from "./karaokeRoom";

/** What a following device shows above the lyrics. */
export type FollowInfo = {
  itemId: number;
  /** A video from a site the room is on (`youtube:<id>`), instead of a library track. */
  songKey?: string;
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
  songKey?: string,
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
      songKey,
      title: res.data.title,
      artist: res.data.artist ?? undefined,
      album: res.data.album ?? undefined,
      durationMs: res.data.durationMs ?? undefined,
      cover,
    };
  }
  if (songKey) {
    // A video has no cover in the library; the page shows its title alone.
    const song = await client.GET("/api/v1/online/songs/{key}", {
      params: { path: { key: songKey } },
    });
    if (!song.data) return null;
    return {
      itemId,
      songKey,
      title: song.data.title,
      artist: song.data.artist ?? undefined,
      album: song.data.album ?? undefined,
      durationMs: song.data.durationMs ?? undefined,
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
