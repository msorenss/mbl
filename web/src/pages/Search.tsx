import { useSearchParams } from "@solidjs/router";
import {
  createEffect,
  createMemo,
  createResource,
  createSignal,
  For,
  on,
  onCleanup,
  Show,
} from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { loadLists } from "../components/KaraokeLists";
import { Group } from "../components/KaraokeSearch";
import { OnlinePlayer } from "../components/OnlinePlayer";
import { PosterCard } from "../components/PosterCard";
import { SearchPlaces, WebTvFound } from "../components/SearchPlaces";
import { Button } from "../components/ui";
import { AppIcon } from "../components/ui/AppIcon";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { type ChosenSong, type KaraokeHit, songOf } from "../utils/karaokeSearch";
import { videoSource } from "../utils/karaokeVideo";
import { placeName, useSearchEverywhere } from "../utils/searchEverywhere";

type SearchGroup = components["schemas"]["SearchGroup"];

export function Search() {
  const [query, setQuery] = createSignal("");
  const [results, setResults] = createSignal<SearchGroup[]>([]);
  const [loading, setLoading] = createSignal(false);
  const [hasSearched, setHasSearched] = createSignal(false);

  const { t } = useI18n();
  const { playItem } = usePlayer();
  const everywhere = useSearchEverywhere();
  const [lists, { refetch }] = createResource(
    () => everywhere.found().some((f) => f.karaoke),
    loadLists,
  );

  // `?q=` comes from the quick search; `?play=&title=` is a video over the results, which stay
  // behind it.
  const [params, setParams] = useSearchParams();
  const video = createMemo(() => videoSource(params.play, params.title), undefined, {
    equals: (a, b) => a?.url === b?.url,
  });
  const [song, setSong] = createSignal<{ url: string; song?: ChosenSong }>();
  let chosen: HTMLElement | null = null;
  const play = (url: string, title: string, sung?: ChosenSong) => {
    setSong({ url, song: sung });
    chosen = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setParams({ play: url, title });
  };
  createEffect(
    on(
      video,
      (playing) => {
        if (playing || !chosen?.isConnected) return;
        chosen.focus({ preventScroll: true });
        chosen.scrollIntoView?.({ block: "center" });
        chosen = null;
      },
      { defer: true },
    ),
  );
  const sing = (hit: KaraokeHit) => {
    if (hit.itemId == null) return;
    playItem({
      itemId: hit.itemId,
      title: hit.title,
      subtitle: hit.artist ?? undefined,
      karaoke: true,
    });
  };
  const type = (text: string) => {
    setQuery(text);
    // What the other places found was for other words.
    if (everywhere.searched()) everywhere.clear();
  };
  // Asked for in the address: the places are asked once they are known.
  let asked = "";
  createEffect(() => {
    const q = typeof params.q === "string" ? params.q : "";
    if (!q || q === asked) return;
    if (query() !== q) type(q);
    if (everywhere.places().length === 0) return;
    asked = q;
    everywhere.run(q);
  });

  let searchVersion = 0;
  let debounceTimer: number | null = null;

  const performSearch = async (searchTerm: string, version: number) => {
    const q = searchTerm.trim();
    if (!q) {
      setResults([]);
      setHasSearched(false);
      setLoading(false);
      return;
    }

    setLoading(true);
    setHasSearched(true);
    try {
      const { data } = await client.GET("/api/v1/search", {
        params: { query: { q } },
      });
      if (version === searchVersion) setResults(data ?? []);
    } catch {
      if (version === searchVersion) setResults([]);
    } finally {
      if (version === searchVersion) setLoading(false);
    }
  };

  createEffect(() => {
    const q = query();
    const version = ++searchVersion;
    if (debounceTimer) clearTimeout(debounceTimer);
    if (!q.trim()) {
      setResults([]);
      setHasSearched(false);
      setLoading(false);
      return;
    }

    debounceTimer = window.setTimeout(() => {
      performSearch(q, version);
    }, 300);
  });

  onCleanup(() => {
    searchVersion++;
    if (debounceTimer) clearTimeout(debounceTimer);
  });

  const totalResultsCount = () => results().reduce((acc, g) => acc + (g.items?.length || 0), 0);

  const formatKindTitle = (kind: string) => {
    switch (kind) {
      case "movie":
        return "Movies";
      case "show":
        return "TV Shows";
      case "season":
        return "Seasons";
      case "episode":
        return "Episodes";
      case "album":
        return "Albums";
      case "track":
        return "Tracks";
      case "extra":
        return "Extras";
      default:
        return kind.charAt(0).toUpperCase() + kind.slice(1);
    }
  };

  return (
    <>
      <Show when={video()} keyed>
        {(source) => (
          <OnlinePlayer
            source={source}
            song={song()?.url === source.url ? song()?.song : undefined}
            onClose={() => setParams({ play: undefined, title: undefined }, { replace: true })}
            onPlay={(url, title) => setParams({ play: url, title })}
          />
        )}
      </Show>
      <div style={{ display: video() ? "none" : undefined }}>
        {/* Header */}
        <div style={{ "margin-bottom": "24px" }}>
          <h1 style={{ margin: "0 0 6px" }}>Search</h1>
          <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "14px" }}>
            Instant search across all media libraries, genres, and titles
          </p>
        </div>

        {/* Search Input Box */}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            everywhere.run(query());
          }}
          style={{ "max-width": "760px", "margin-bottom": "32px" }}
        >
          <div style={{ display: "flex", gap: "10px" }}>
            <div style={{ flex: 1, "min-width": 0, position: "relative" }}>
              <input
                type="text"
                value={query()}
                onInput={(e) => type(e.currentTarget.value)}
                placeholder="Search for movies, series, episodes…"
                aria-label="Search"
                autofocus
                style={{
                  width: "100%",
                  padding: "14px 18px 14px 44px",
                  background: "var(--bg-surface)",
                  border: "1px solid var(--border)",
                  "border-radius": "var(--radius-md)",
                  color: "var(--text-primary)",
                  "font-size": "16px",
                  outline: "none",
                  "box-shadow": "0 4px 12px rgba(0, 0, 0, 0.2)",
                }}
              />
              <span
                style={{
                  position: "absolute",
                  left: "16px",
                  top: "50%",
                  transform: "translateY(-50%)",
                  display: "flex",
                  color: "var(--text-muted)",
                }}
                aria-hidden="true"
              >
                <AppIcon name="search" />
              </span>
              <Show when={query()}>
                <button
                  type="button"
                  onClick={() => type("")}
                  style={{
                    position: "absolute",
                    right: "14px",
                    top: "50%",
                    transform: "translateY(-50%)",
                    background: "transparent",
                    border: "none",
                    color: "var(--text-muted)",
                    cursor: "pointer",
                    "font-size": "14px",
                    padding: "4px",
                  }}
                >
                  ✕
                </button>
              </Show>
            </div>
            <Show when={everywhere.places().length > 0}>
              <Button type="submit" variant="primary" disabled={query().trim().length < 2}>
                {t("search")}
              </Button>
            </Show>
          </div>
          <SearchPlaces search={everywhere} />
          <Show when={everywhere.places().length > 0 && !everywhere.searched()}>
            <p style={{ margin: "8px 0 0", color: "var(--text-secondary)", "font-size": "13px" }}>
              {t(
                "Your libraries are searched as you type. Press Search to look in the marked places too.",
              )}
            </p>
          </Show>
        </form>

        {/* Loading Indicator */}
        <Show when={loading()}>
          <div style={{ padding: "30px 0", color: "var(--text-muted)", "text-align": "center" }}>
            Searching...
          </div>
        </Show>

        {/* Search Results */}
        <Show when={!loading() && hasSearched()}>
          <Show
            when={totalResultsCount() > 0}
            fallback={
              <Show
                when={everywhere.searched()}
                fallback={
                  <div
                    style={{
                      padding: "48px 24px",
                      "text-align": "center",
                      background: "var(--bg-surface)",
                      border: "1px solid var(--border)",
                      "border-radius": "var(--radius-md)",
                      color: "var(--text-muted)",
                    }}
                  >
                    No results found matching "{query()}".
                  </div>
                }
              >
                <h2 style={{ margin: "0 0 4px", "font-size": "17px" }}>{t("libraries")}</h2>
                <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}>
                  {t("No results found")}
                </p>
              </Show>
            }
          >
            <div style={{ display: "flex", "flex-direction": "column", gap: "36px" }}>
              <For each={results()}>
                {(group) => (
                  <Show when={group.items && group.items.length > 0}>
                    <div>
                      <h2
                        style={{
                          margin: "0 0 16px",
                          "font-size": "18px",
                          "font-weight": "700",
                          display: "flex",
                          "align-items": "center",
                          gap: "8px",
                        }}
                      >
                        <span>{formatKindTitle(group.kind)}</span>
                        <span
                          style={{
                            "font-size": "12px",
                            color: "var(--text-muted)",
                            "font-weight": "500",
                          }}
                        >
                          ({group.items.length})
                        </span>
                      </h2>

                      <div
                        style={{
                          display: "grid",
                          "grid-template-columns": "repeat(auto-fill, minmax(150px, 1fr))",
                          gap: "16px",
                        }}
                      >
                        <For each={group.items}>{(item) => <PosterCard item={item} />}</For>
                      </div>
                    </div>
                  </Show>
                )}
              </For>
            </div>
          </Show>
        </Show>

        <div style={{ "margin-top": "36px" }}>
          <For each={everywhere.found().map((f) => f.id)}>
            {(id) => {
              const part = () => everywhere.found().find((f) => f.id === id);
              return (
                <>
                  <Show when={part()?.karaoke}>
                    {(group) => (
                      <Group
                        group={group()}
                        name={placeName(t, id)}
                        alone={false}
                        lists={lists() || []}
                        onAdded={() => void refetch()}
                        onSing={sing}
                        onSingVideo={(hit, url, title) => play(url, title, songOf(hit))}
                      />
                    )}
                  </Show>
                  <Show when={part()?.webtv}>
                    {(found) => <WebTvFound found={found()} onPlay={(s) => play(s.url, s.title)} />}
                  </Show>
                </>
              );
            }}
          </For>
        </div>
      </div>
    </>
  );
}
export default Search;
