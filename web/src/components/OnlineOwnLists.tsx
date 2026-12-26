import { createSignal, For, onCleanup, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { OnlineThumb } from "./OnlineThumb";
import { Button } from "./ui/Button";

type Source = components["schemas"]["OnlineSource"];
type Saved = components["schemas"]["OnlineSavedVideo"];
type Search = components["schemas"]["OnlineRecentSearch"];

/** The videos this account saved in WebTV; `onError` gets what went wrong when saving. */
export function useSavedVideos(onError: (message: string) => void) {
  const { t } = useI18n();
  const [videos, setVideos] = createSignal<Saved[]>([]);
  const busy = new Set<string>();
  let disposed = false;
  onCleanup(() => {
    disposed = true;
  });
  const saved = (url: string) => videos().find((v) => v.source.url === url);
  const load = async () => {
    const res = await client.GET("/api/v1/online/saved").catch(() => undefined);
    if (!disposed && Array.isArray(res?.data)) setVideos(res.data);
  };
  void load();
  const toggle = async (source: Pick<Source, "url" | "title">) => {
    if (busy.has(source.url)) return;
    busy.add(source.url);
    const old = saved(source.url);
    try {
      if (old) {
        const res = await client.DELETE("/api/v1/online/saved/{id}", {
          params: { path: { id: old.source.id } },
        });
        // Removed on another device already: gone is gone.
        if (res.error && res.response.status !== 404) throw res.error;
        if (!disposed) setVideos((all) => all.filter((v) => v.source.id !== old.source.id));
      } else {
        const res = await client.POST("/api/v1/online/saved", {
          body: { url: source.url, title: source.title },
        });
        const added = res.data;
        if (!added) throw res.error;
        if (!disposed)
          setVideos((all) => [added, ...all.filter((v) => v.source.id !== added.source.id)]);
      }
    } catch (cause) {
      if (!disposed) onError(apiErrorMessage(cause, t("Could not save the video.")));
    } finally {
      busy.delete(source.url);
    }
  };
  return { videos, saved, toggle };
}

/** What this account searched for last in WebTV. */
export function useRecentSearches() {
  const [searches, setSearches] = createSignal<Search[]>([]);
  let disposed = false;
  onCleanup(() => {
    disposed = true;
  });
  const load = async () => {
    const res = await client.GET("/api/v1/online/searches").catch(() => undefined);
    if (!disposed && Array.isArray(res?.data)) setSearches(res.data);
  };
  void load();
  const clear = async () => {
    const res = await client.DELETE("/api/v1/online/searches").catch(() => undefined);
    if (!disposed && res && !res.error) setSearches([]);
  };
  return { searches, load, clear };
}

export function RecentSearches(props: {
  searches: Search[];
  onSearch: (query: string) => void;
  onClear: () => void;
}) {
  const { t } = useI18n();
  return (
    <Show when={props.searches.length > 0}>
      <section aria-label={t("Recent searches")}>
        <h3>{t("Recent searches")}</h3>
        <div style={{ display: "flex", "flex-wrap": "wrap", gap: "8px" }}>
          <For each={props.searches.slice(0, 10)}>
            {(search) => (
              <Button
                type="button"
                size="sm"
                variant="secondary"
                onClick={() => props.onSearch(search.query)}
              >
                {search.query}
              </Button>
            )}
          </For>
          <Button type="button" size="sm" variant="ghost" onClick={() => props.onClear()}>
            {t("Clear searches")}
          </Button>
        </div>
      </section>
    </Show>
  );
}

export function SavedVideos(props: {
  videos: Saved[];
  onPlay: (source: Source) => void;
  onRemove: (source: Source) => void;
}) {
  const { t } = useI18n();
  return (
    <Show when={props.videos.length > 0}>
      <section aria-label={t("Saved videos")}>
        <h3>{t("Saved videos")}</h3>
        <For each={props.videos}>
          {(video) => (
            <div
              style={{
                display: "flex",
                gap: "8px",
                "align-items": "center",
                "flex-wrap": "wrap",
                margin: "0 0 8px",
              }}
            >
              <OnlineThumb source={video.source} width="96px" />
              <Button type="button" variant="secondary" onClick={() => props.onPlay(video.source)}>
                {video.source.title}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                aria-label={`${t("Remove from saved")}: ${video.source.title}`}
                onClick={() => props.onRemove(video.source)}
              >
                ✕
              </Button>
            </div>
          )}
        </For>
      </section>
    </Show>
  );
}
