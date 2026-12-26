import { useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useRecentSearches, useSavedVideos } from "../components/OnlineOwnLists";
import { OnlinePlayer } from "../components/OnlinePlayer";
import { onlineFacts } from "../components/OnlineThumb";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import { clock } from "../utils/clips";
import { videoSource } from "../utils/karaokeVideo";
import { webUrl } from "../utils/webUrl";
import { focusElement } from "./spatialNav";
import { TvKeys } from "./TvKeys";
import { useTv } from "./TvShell";

type Source = components["schemas"]["OnlineSource"];
type Watched = components["schemas"]["OnlineHistoryEntry"];

/** What a TV can try to play: a page that needs a sign-in or is gone only opens in a browser. */
export function tvSources(found: { results: Source[]; indexed: Source[] }): Source[] {
  const seen = new Set<string>();
  return [...found.results, ...found.indexed].filter((s) => {
    if (s.availability === "restricted" || s.availability === "unavailable") return false;
    if (!webUrl(s.url) || seen.has(s.url)) return false;
    seen.add(s.url);
    return true;
  });
}

const host = (url: string) => new URL(url).hostname.replace(/^www\./, "");

/** A video as a 16:9 card; OK plays it. */
function VideoCard(props: {
  source: Source;
  key: string;
  /** How far it was watched, 0–100. */
  progress?: number;
  onPlay: () => void;
}) {
  const { t } = useI18n();
  const { locale } = useTheme();
  const [failed, setFailed] = createSignal(false);
  const length = () => (props.source.durationMs ? clock(props.source.durationMs) : undefined);
  const facts = () =>
    [
      props.source.canPlay && t("Ready to play"),
      length(),
      onlineFacts(props.source, locale()) || host(props.source.url),
    ]
      .filter(Boolean)
      .join(" · ");
  return (
    <button
      type="button"
      class="tv-wide"
      data-tv-focus
      data-tv-key={props.key}
      onClick={() => props.onPlay()}
    >
      <Show
        when={!failed() && props.source.thumbnail}
        fallback={<div class="tv-art missing">{host(props.source.url)}</div>}
      >
        {(picture) => (
          <img
            class="tv-art"
            src={picture()}
            alt=""
            loading="lazy"
            onError={() => setFailed(true)}
          />
        )}
      </Show>
      <Show when={props.progress}>
        {(percent) => (
          <div class="tv-progress" style={{ top: "auto" }}>
            <span style={{ width: `${percent()}%` }} />
          </div>
        )}
      </Show>
      <div class="tv-caption">
        <span class="title">{props.source.title}</span>
        <span class="meta">{facts()}</span>
      </div>
    </button>
  );
}

/**
 * WebTV in TV mode: search the web, or go on with what was played, with a remote or a
 * controller. OK plays at once; the server looks for the stream.
 */
export default function TvWebTv() {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const [params, setParams] = useSearchParams();
  const [query, setText] = createSignal("");
  const [found, setFound] = createSignal<Source[]>();
  const [watched, setWatched] = createSignal<Watched[]>([]);
  const [searching, setSearching] = createSignal(false);
  const [error, setError] = createSignal("");
  const mine = useSavedVideos(setError);
  const recent = useRecentSearches();
  let request: AbortController | undefined;
  let disposed = false;
  onCleanup(() => {
    disposed = true;
    request?.abort();
  });

  const card = (key: string) =>
    document.querySelector<HTMLElement>(`[data-tv-key="${CSS.escape(key)}"]`);
  let playedFrom: string | undefined;
  // Drawing a list again takes the focus with the card that had it.
  const keepFocus = () =>
    queueMicrotask(() => {
      const active = document.activeElement;
      if (disposed || video() || (active && active !== document.body)) return;
      const el = playedFrom && card(playedFrom);
      if (el) focusElement(el);
      else screenReady();
    });

  const loadWatched = async () => {
    const res = await client.GET("/api/v1/online/history").catch(() => undefined);
    if (disposed) return;
    if (res?.data) setWatched(res.data);
    // Turned off, or not for this profile: say it before anyone types a search.
    else if (res?.error) setError(apiErrorMessage(res.error, t("onlineSearchError")));
    keepFocus();
  };
  void loadWatched();

  const setQuery = (text: string) => {
    setText(text);
    if (text.trim()) return;
    request?.abort();
    setSearching(false);
    setFound(undefined);
    setError("");
  };
  const search = async () => {
    const q = query().trim();
    if (q.length < 2 || q.length > 160) return;
    request?.abort();
    const mine = new AbortController();
    request = mine;
    setSearching(true);
    setFound(undefined);
    setError("");
    const from = document.activeElement;
    try {
      const res = await client.GET("/api/v1/online/search", {
        params: { query: { q } },
        signal: AbortSignal.any([mine.signal, AbortSignal.timeout(120000)]),
      });
      if (mine.signal.aborted) return;
      if (!res.data) setError(apiErrorMessage(res.error, t("onlineSearchError")));
      else {
        const sources = tvSources(res.data);
        setFound(sources);
        void recent.load();
        // On to the first video, unless the remote has moved meanwhile.
        const first = sources[0] && card(`hit-${sources[0].id}`);
        if (first && document.activeElement === from) focusElement(first);
      }
    } catch {
      if (!mine.signal.aborted) setError(t("onlineSearchError"));
    } finally {
      if (request === mine) setSearching(false);
    }
  };

  const searchAgain = (text: string) => {
    setText(text);
    // The button goes away with the list; the first video then takes the focus from the field.
    const field = card("input");
    if (field) focusElement(field);
    void search();
  };

  // The video plays over the page. The address is replaced, so Back in the list leaves the page.
  const video = createMemo(() => videoSource(params.play, params.title), undefined, {
    equals: (a, b) => a?.url === b?.url,
  });
  const play = (source: Source, key: string) => {
    playedFrom = key;
    setParams({ play: source.url, title: source.title }, { replace: true });
  };
  createEffect(
    on(
      video,
      (playing) => {
        // The focus must not stay on a card under the video.
        if (playing) (document.activeElement as HTMLElement | null)?.blur();
        else keepFocus();
      },
      { defer: true },
    ),
  );

  return (
    <div class="tv-search">
      <div>
        <input
          type="search"
          value={query()}
          maxLength={160}
          onInput={(e) => setQuery(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void search();
          }}
          placeholder={t("Web search")}
          aria-label={t("Web search")}
          data-tv-focus
          data-tv-key="input"
        />
        <TvKeys value={query()} onChange={setQuery} onSearch={() => void search()} />
      </div>
      <div>
        <Show when={error()}>
          <p role="alert">{error()}</p>
        </Show>
        <Show when={searching()}>
          <p class="tv-note" role="status">
            {t("Searching…")}
          </p>
        </Show>
        <Show
          when={found()}
          fallback={
            <Show when={!searching()}>
              <Show when={recent.searches().length > 0}>
                <section class="tv-row">
                  <h2>{t("Recent searches")}</h2>
                  <div class="tv-actions">
                    <For each={recent.searches().slice(0, 6)}>
                      {(row) => (
                        <button
                          type="button"
                          class="tv-button"
                          data-tv-focus
                          data-tv-key={`search-${row.query}`}
                          onClick={() => searchAgain(row.query)}
                        >
                          {row.query}
                        </button>
                      )}
                    </For>
                    <button
                      type="button"
                      class="tv-button"
                      data-tv-focus
                      data-tv-key="clear-searches"
                      onClick={() => void recent.clear().then(keepFocus)}
                    >
                      {t("Clear searches")}
                    </button>
                  </div>
                </section>
              </Show>
              <Show when={mine.videos().length > 0}>
                <section class="tv-row">
                  <h2>{t("Saved videos")}</h2>
                  <div class="tv-grid tv-videos">
                    <For each={mine.videos()}>
                      {(row) => (
                        <VideoCard
                          source={row.source}
                          key={`saved-${row.source.id}`}
                          onPlay={() => play(row.source, `saved-${row.source.id}`)}
                        />
                      )}
                    </For>
                  </div>
                </section>
              </Show>
              <Show when={watched().length > 0}>
                <section class="tv-row">
                  <h2>{t("onlineRecent")}</h2>
                  <div class="tv-grid tv-videos">
                    <For each={watched()}>
                      {(row) => (
                        <VideoCard
                          source={row.source}
                          key={`recent-${row.source.id}`}
                          progress={
                            row.duration > 0
                              ? Math.min(100, (row.position / row.duration) * 100)
                              : undefined
                          }
                          onPlay={() => play(row.source, `recent-${row.source.id}`)}
                        />
                      )}
                    </For>
                  </div>
                </section>
              </Show>
            </Show>
          }
        >
          {(sources) => (
            <Show
              when={sources().length > 0}
              fallback={<p class="tv-note">{t("No results found")}</p>}
            >
              <div class="tv-grid tv-videos">
                <For each={sources()}>
                  {(source) => (
                    <VideoCard
                      source={source}
                      key={`hit-${source.id}`}
                      onPlay={() => play(source, `hit-${source.id}`)}
                    />
                  )}
                </For>
              </div>
            </Show>
          )}
        </Show>
      </div>
      <Show when={video()} keyed>
        {(source) => (
          <OnlinePlayer
            tv
            lyrics="off"
            source={source}
            save={{ saved: !!mine.saved(source.url), toggle: () => void mine.toggle(source) }}
            onSaved={() => void loadWatched()}
            onClose={() => setParams({ play: undefined, title: undefined }, { replace: true })}
          />
        )}
      </Show>
    </div>
  );
}
