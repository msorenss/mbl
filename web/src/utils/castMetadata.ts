import client from "../api/client";
import type { components } from "../api/schema";
import type { CastMediaOptions } from "./cast";

type ItemDetail = components["schemas"]["ItemDetail"];
export type CastMetadata = Pick<CastMediaOptions, "kind" | "artist" | "album">;

/** A title's parent's title (a track's album, an album's artist), or undefined. */
async function parentTitle(id: number | null | undefined) {
  if (!id) return undefined;
  const parent = await client.GET("/api/v1/items/{id}", { params: { path: { id } } });
  return parent.data ? { title: parent.data.title, parentId: parent.data.parentId } : undefined;
}

/**
 * What a Cast receiver or speaker shows under a song or an audiobook: the artist and album, or
 * the authors and the book. Films and episodes get nothing (their own title is enough).
 */
export async function castMetadataFor(item: ItemDetail | undefined): Promise<CastMetadata> {
  if (!item) return {};
  if (item.kind === "track") {
    const album = await parentTitle(item.parentId);
    const artist = await parentTitle(album?.parentId);
    return { kind: "music", album: album?.title, artist: artist?.title };
  }
  if (item.kind === "audiobook") {
    const book = await parentTitle(item.parentId);
    return {
      kind: "audiobook",
      artist: item.authors?.length ? item.authors.join(", ") : undefined,
      album: book?.title,
    };
  }
  return {};
}
