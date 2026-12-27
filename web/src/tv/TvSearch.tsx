import { useSearchParams } from "@solidjs/router";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { OnlinePlayer } from "../components/OnlinePlayer";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { type ChosenSong, findVideos, songName, songOf } from "../utils/karaokeSearch";
import { videoSource } from "../utils/karaokeVideo";
import { placeName, useSearchEverywhere } from "../utils/searchEverywhere";
import { focusElement } from "./spatialNav";
import { TvCard } from "./TvCard";
import { Found, type Song } from "./TvKaraoke";
import { TvKeys } from "./TvKeys";
import { useTv } from "./TvShell";
import { VideoCard } from "./TvWebTv";

type ItemSummary = components["schemas"]["ItemSummary"];

/** Search results the TV can open: whole titles, not single episodes or tracks first. */
export function tvResults(groups: { items: ItemSummary[] }[]) {
  const all = groups.flatMap((g) => g.items);
  const rank = (k: string) =>
    k === "movie" || k === "show" ? 0 : k === "album" || k === "artist" ? 1 : 2;
  return [...all].sort((a, b) => rank(a.kind) - rank(b.kind)).slice(0, 60);
}

export default function TvSearch() {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const [query, setQuery] = createSignal("");
  const [results, setResults] = createSignal<ItemSummary[]>([]);
  const [searched, setSearched] = createSignal(false);
  let timer: number | undefined;
  let version = 0;

  const { playItem } = usePlayer();
  const everywhere = useSearchEverywhere();
  const [note, setNote] = createSignal("");
  const [params, setParams] = useSearchParams();
  // The video plays over the page. The address is replaced, so Back in the list leaves the page.
  const video = createMemo(() => videoSource(params.play, params.title), undefined, {
    equals: (a, b) => a?.url === b?.url,
  });
  const [chosen, setChosen] = createSignal<{ url: string; karaoke: boolean; song?: ChosenSong }>();
  const choice = (url: string) => (chosen()?.url === url ? chosen() : undefined);
  let playedFrom = "";
  let finding = 0;

  onMount(screenReady);
  onCleanup(() => {
    window.clearTimeout(timer);
    finding += 1;
  });

  const play = (key: string, url: string, title: string, karaoke: boolean, song?: ChosenSong) => {
    playedFrom = key;
    setChosen({ url, karaoke, song });
    setParams({ play: url, title }, { replace: true });
  };
  createEffect(
    on(
      video,
      (playing) => {
        // The focus must not stay on a card under the video.
        if (playing) (document.activeElement as HTMLElement | null)?.blur();
        else
          queueMicrotask(() => {
            const el = document.querySelector<HTMLElement>(
              `[data-tv-key="${CSS.escape(playedFrom)}"]`,
            );
            if (el) focusElement(el);
            else screenReady();
          });
      },
      { defer: true },
    ),
  );
  const sing = async (song: Song, key: string) => {
    const mine = ++finding;
    setNote("");
    if (song.itemId != null)
      playItem({
        itemId: song.itemId,
        title: song.title,
        subtitle: song.artist ?? undefined,
        karaoke: true,
      });
    else if (song.url) play(key, song.url, songName(song), true, song.chosen);
    else if (song.hit) {
      // The best video; the Karaoke screen lets one choose.
      setNote("Searching…");
      const videos = await findVideos(song.hit);
      if (mine !== finding) return;
      setNote(
        !videos
          ? "Could not search here right now."
          : videos.length === 0
            ? "Found no video of this song."
            : "",
      );
      if (videos?.[0]) play(key, videos[0].url, videos[0].title, true, songOf(song.hit));
    }
  };
  const searchOut = () => {
    window.clearTimeout(timer);
    void run(query());
    finding += 1;
    setNote("");
    everywhere.run(query());
  };

  const run = async (q: string) => {
    const v = ++version;
    if (q.trim().length < 2) {
      setResults([]);
      setSearched(false);
      return;
    }
    const res = await client
      .GET("/api/v1/search", { params: { query: { q: q.trim() } } })
      .catch(() => undefined);
    if (v !== version) return;
    setResults(tvResults(res?.data ?? []));
    setSearched(true);
  };
  const update = (q: string) => {
    setQuery(q);
    // What the other places found was for other words.
    if (everywhere.searched()) everywhere.clear();
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void run(q), 350);
  };

  return (
    <div class="tv-search">
      <div>
        <input
          type="search"
          value={query()}
          onInput={(e) => update(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") searchOut();
          }}
          placeholder={t("search")}
          aria-label={t("search")}
          data-tv-focus
          data-tv-key="input"
        />
        <TvKeys
          value={query()}
          onChange={update}
          onSearch={everywhere.places().length > 0 ? searchOut : undefined}
        />
      </div>
      <div>
        <Show when={everywhere.places().length > 0}>
          <fieldset class="tv-actions" aria-label={t("Where to search")}>
            <For each={everywhere.places()}>
              {(id) => (
                <button
                  type="button"
                  class="tv-button"
                  classList={{ primary: everywhere.isOn(id) }}
                  aria-pressed={everywhere.isOn(id)}
                  data-tv-focus
                  data-tv-key={`place-${id}`}
                  onClick={() => everywhere.toggle(id)}
                >
                  {everywhere.isOn(id) ? "✓ " : ""}
                  {placeName(t, id)}
                </button>
              )}
            </For>
          </fieldset>
        </Show>
        <Show when={note()}>
          <p class="tv-note" role="status">
            {t(note())}
          </p>
        </Show>
        <Show when={searched() && results().length === 0}>
          <Show when={everywhere.searched()}>
            <h2>{t("libraries")}</h2>
          </Show>
          <p class="tv-note">{t("No results found")}</p>
        </Show>
        <div class="tv-grid">
          <For each={results()}>{(item) => <TvCard item={item} key={`hit-${item.id}`} />}</For>
        </div>
        <For each={everywhere.found().map((f) => f.id)}>
          {(id) => {
            const part = () => everywhere.found().find((f) => f.id === id);
            return (
              <>
                <Show when={part()?.karaoke}>
                  {(group) => (
                    <Found
                      group={group()}
                      name={placeName(t, id)}
                      onSing={(song, key) => void sing(song, key)}
                    />
                  )}
                </Show>
                <Show when={part()?.webtv}>
                  {(found) => (
                    <section class="tv-row" aria-busy={found().videos === undefined}>
                      <h2>{t("webtv")}</h2>
                      <Show when={found().videos === undefined}>
                        <p class="tv-note" role="status">
                          {t("Searching…")}
                        </p>
                      </Show>
                      <Show when={found().warning}>
                        <p class="tv-note">{found().warning}</p>
                      </Show>
                      <Show when={found().videos?.length === 0 && !found().warning}>
                        <p class="tv-note">{t("No results found")}</p>
                      </Show>
                      <div class="tv-grid tv-videos">
                        <For each={found().videos}>
                          {(source) => (
                            <VideoCard
                              source={source}
                              key={`web-${source.id}`}
                              onPlay={() =>
                                play(`web-${source.id}`, source.url, source.title, false)
                              }
                            />
                          )}
                        </For>
                      </div>
                    </section>
                  )}
                </Show>
              </>
            );
          }}
        </For>
      </div>
      <Show when={video()} keyed>
        {(source) => (
          <OnlinePlayer
            tv
            lyrics={choice(source.url)?.karaoke ? undefined : "off"}
            source={source}
            song={choice(source.url)?.song}
            onClose={() => setParams({ play: undefined, title: undefined }, { replace: true })}
          />
        )}
      </Show>
    </div>
  );
}
