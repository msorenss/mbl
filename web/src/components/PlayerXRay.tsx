import { createResource, createSignal, For, onCleanup, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { personPhotoUrl } from "../utils/personPhoto";
import { names } from "./BookDetail";
import { artistFacts, eyebrow } from "./MusicDetail";

type Context = components["schemas"]["LiveSessionContext"];
type Credit = components["schemas"]["Credit"];
type Item = components["schemas"]["ItemDetail"];

/** The playing item with its parent and grandparent (album and artist, or the audiobook). */
async function family(id: number): Promise<{ item: Item; parent?: Item; top?: Item } | null> {
  const get = async (itemId: number) =>
    (await client.GET("/api/v1/items/{id}", { params: { path: { id: itemId } } })).data;
  const item = await get(id);
  if (!item) return null;
  const parent = item.parentId ? await get(item.parentId) : undefined;
  const top = parent?.parentId ? await get(parent.parentId) : undefined;
  return { item, parent, top };
}

const poster = (item: Item | undefined, w = 160) => {
  const art =
    item?.artwork.find((a) => a.kind === "poster") ??
    item?.inheritedArtwork?.find((a) => a.kind === "poster");
  return art ? `/api/v1/images/${art.id}?w=${w}` : null;
};

/** At most `max` characters, cut at a sentence or word. */
export function shortText(text: string, max = 420): string {
  if (text.length <= max) return text;
  const cut = text.slice(0, max);
  const sentence = cut.lastIndexOf(". ");
  return sentence > max / 2 ? cut.slice(0, sentence + 1) : `${cut.slice(0, cut.lastIndexOf(" "))}…`;
}

/**
 * X-Ray: who is in the title, the chapter, the line on screen and what MBL sees in the scene
 * (objects and a sentence when an AI model is installed). Nothing after the viewer's
 * position is shown.
 */
export default function PlayerXRay(props: {
  itemId: number;
  sessionId: () => string | null | undefined;
  onClose: () => void;
}) {
  const [people] = createResource(
    () => props.itemId,
    async (id) => {
      const res = await client.GET("/api/v1/items/{id}", { params: { path: { id } } });
      const credits: Credit[] = res.data?.people ?? [];
      return credits.filter((c) => c.role === "actor").slice(0, 16);
    },
  );
  const { locale } = useI18n();
  const [about] = createResource(
    () => props.itemId,
    (id) => family(id).catch(() => null),
  );
  // A song: its album (parent) and artist (grandparent). An audiobook part: the book.
  const album = () => (about()?.parent?.kind === "album" ? about()?.parent : undefined);
  const artist = () => (about()?.top?.kind === "artist" ? about()?.top : undefined);
  const book = () =>
    about()?.item.kind === "audiobook" || about()?.item.kind === "book"
      ? about()?.item
      : about()?.parent?.kind === "audiobook"
        ? about()?.parent
        : undefined;
  const isFilm = () => !album() && !artist() && !book() && about()?.item.kind !== "track";
  const [context, setContext] = createSignal<Context | null>(null);
  const [unavailable, setUnavailable] = createSignal(false);

  const load = async () => {
    const id = props.sessionId();
    if (!id) return;
    try {
      const res = await client.GET("/api/v1/companion/sessions/{id}/context", {
        params: { path: { id } },
      });
      if (res.data) {
        setContext(res.data);
        setUnavailable(false);
      } else setUnavailable(true);
    } catch {
      setUnavailable(true);
    }
  };
  void load();
  const timer = window.setInterval(() => void load(), 10_000);
  onCleanup(() => window.clearInterval(timer));

  return (
    <aside class="mbl-player-xray" aria-label="X-Ray">
      <header>
        <strong>X-Ray</strong>
        <button type="button" onClick={props.onClose} aria-label="Close X-Ray">
          ✕
        </button>
      </header>
      <Show when={context()}>
        {(ctx) => (
          <section>
            <Show when={ctx().currentChapter}>
              <p class="mbl-xray-chapter">{ctx().currentChapter}</p>
            </Show>
            <Show when={ctx().currentSubtitleCue}>
              <blockquote>{ctx().currentSubtitleCue}</blockquote>
            </Show>
            <Show when={ctx().scene}>
              {(scene) => (
                <div class="mbl-xray-scene">
                  <Show when={scene().description}>
                    <p>{scene().description}</p>
                  </Show>
                  <Show when={scene().objects.length > 0}>
                    <p>
                      <small>In the picture: {scene().objects.join(", ")}</small>
                    </p>
                  </Show>
                </div>
              )}
            </Show>
          </section>
        )}
      </Show>
      <Show when={artist()}>
        {(a) => (
          <section class="mbl-xray-about">
            <h3>Artist</h3>
            <div class="mbl-xray-head">
              <Show when={poster(a())}>
                {(src) => <img class="mbl-xray-thumb mbl-xray-round" src={src()} alt="" />}
              </Show>
              <span>
                <a href={`/item/${a().id}`}>{a().title}</a>
                <small>
                  {[eyebrow("artist", a().music), ...artistFacts(a().music, locale())]
                    .filter((f) => f !== "Artist")
                    .join(" · ")}
                </small>
              </span>
            </div>
            <Show when={a().summary}>{(text) => <p>{shortText(text())}</p>}</Show>
            <Show when={a().music?.bioUrl}>
              {(url) => (
                <small>
                  <a href={url()} target="_blank" rel="noopener noreferrer">
                    Wikipedia
                  </a>{" "}
                  · CC BY-SA 4.0
                </small>
              )}
            </Show>
          </section>
        )}
      </Show>
      <Show when={album()}>
        {(al) => (
          <section class="mbl-xray-about">
            <h3>Album</h3>
            <div class="mbl-xray-head">
              <Show when={poster(al())}>
                {(src) => <img class="mbl-xray-thumb" src={src()} alt="" />}
              </Show>
              <span>
                <a href={`/item/${al().id}`}>{al().title}</a>
                <small>
                  {[
                    eyebrow("album", al().music),
                    al().originallyAvailableAt ?? al().year?.toString(),
                    al().studio,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </small>
              </span>
            </div>
            <Show when={al().genres.length > 0}>
              <p>
                <small>{al().genres.join(", ")}</small>
              </p>
            </Show>
          </section>
        )}
      </Show>
      <Show when={book()}>
        {(b) => (
          <section class="mbl-xray-about">
            <h3>Book</h3>
            <div class="mbl-xray-head">
              <Show when={poster(b())}>
                {(src) => <img class="mbl-xray-thumb" src={src()} alt="" />}
              </Show>
              <span>
                <a href={`/item/${b().id}`}>{b().title}</a>
                <Show when={(b().authors ?? []).length > 0}>
                  <small>{names(b().authors ?? [])}</small>
                </Show>
                <Show when={(b().narrators ?? []).length > 0}>
                  <small>{`Read by ${names(b().narrators ?? [])}`}</small>
                </Show>
                <Show when={b().series}>
                  <small>{b().series}</small>
                </Show>
              </span>
            </div>
            <Show when={b().summary}>{(text) => <p>{shortText(text())}</p>}</Show>
          </section>
        )}
      </Show>
      <Show when={unavailable() && !context() && isFilm()}>
        <p>
          <small>Scene details are not available for this playback.</small>
        </p>
      </Show>
      <Show when={isFilm()}>
        <h3>Cast</h3>
        <Show
          when={(people() ?? []).length > 0}
          fallback={
            <p>
              <small>No cast listed.</small>
            </p>
          }
        >
          <ul class="mbl-xray-cast">
            <For each={people()}>
              {(person) => (
                <li>
                  <Show
                    when={person.photo}
                    fallback={<span class="mbl-xray-face" aria-hidden="true" />}
                  >
                    <img
                      class="mbl-xray-face"
                      src={personPhotoUrl(person.id, 96)}
                      alt=""
                      loading="lazy"
                    />
                  </Show>
                  <span>
                    <a href={`/search?q=${encodeURIComponent(person.name)}`}>{person.name}</a>
                    <Show when={person.character}>
                      <small>{person.character}</small>
                    </Show>
                  </span>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </Show>
    </aside>
  );
}
