import { type Accessor, createResource, Show } from "solid-js";
import client from "../../api/client";
import type { components } from "../../api/schema";

type ItemDetail = components["schemas"]["ItemDetail"];

export interface NowPlayingInfo {
  /** The cover (the track's own or its album's), as an image URL. */
  cover: string | null;
  album: string | null;
  artist: string | null;
}

/** The poster of an item, or the one it inherits from its album. */
export function coverOf(item: ItemDetail, width = 640): string | null {
  const art =
    item.artwork.find((a) => a.kind === "poster") ??
    item.inheritedArtwork?.find((a) => a.kind === "poster");
  return art ? `/api/v1/images/${art.id}?w=${width}` : null;
}

async function load(id: number): Promise<NowPlayingInfo | null> {
  const get = async (itemId: number) =>
    (await client.GET("/api/v1/items/{id}", { params: { path: { id: itemId } } })).data ?? null;
  const track = await get(id);
  if (track?.kind !== "track") return null;
  const album = track.parentId ? await get(track.parentId) : null;
  const artist =
    album?.kind === "album" && album.parentId
      ? await get(album.parentId)
      : album?.kind === "artist"
        ? album
        : null;
  return {
    cover: coverOf(track) ?? (album ? coverOf(album) : null),
    album: album?.kind === "album" ? album.title : null,
    artist: artist?.title ?? null,
  };
}

/** Cover, album and artist of the playing track; null for anything but music. */
export function useNowPlaying(itemId: Accessor<number | null | undefined>) {
  const [info] = createResource(
    () => itemId() ?? null,
    (id) => load(id).catch(() => null),
  );
  return () => info() ?? null;
}

/** The cover, blurred and darkened, filling the player behind everything else. */
export function CoverBackdrop(props: { src: string | null }) {
  return (
    <Show when={props.src}>
      {(src) => (
        <div aria-hidden="true" class="mbl-cover-backdrop">
          <img src={src()} alt="" />
        </div>
      )}
    </Show>
  );
}
