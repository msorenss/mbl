import { createResource, createSignal, For, onCleanup, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { personPhotoUrl } from "../utils/personPhoto";

type Context = components["schemas"]["LiveSessionContext"];
type Credit = components["schemas"]["Credit"];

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
      <Show when={unavailable() && !context()}>
        <p>
          <small>Scene details are not available for this playback.</small>
        </p>
      </Show>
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
    </aside>
  );
}
