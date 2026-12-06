import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { TvCard } from "./TvCard";
import { useTv } from "./TvShell";

type ItemSummary = components["schemas"]["ItemSummary"];

/** On-screen letters for remotes without a keyboard. */
export const KEYS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"];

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

  onMount(screenReady);
  onCleanup(() => window.clearTimeout(timer));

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
          placeholder={t("search")}
          aria-label={t("search")}
          data-tv-focus
          data-tv-key="input"
        />
        <div class="tv-keys">
          <For each={KEYS}>
            {(k) => (
              <button
                type="button"
                class="tv-key"
                data-tv-focus
                data-tv-key={`key-${k}`}
                onClick={() => update(query() + k.toLowerCase())}
              >
                {k}
              </button>
            )}
          </For>
          <button
            type="button"
            class="tv-key wide"
            data-tv-focus
            data-tv-key="key-space"
            onClick={() => update(`${query()} `)}
          >
            {t("Space")}
          </button>
          <button
            type="button"
            class="tv-key wide"
            data-tv-focus
            data-tv-key="key-back"
            onClick={() => update(query().slice(0, -1))}
          >
            ⌫
          </button>
          <button
            type="button"
            class="tv-key wide"
            data-tv-focus
            data-tv-key="key-clear"
            onClick={() => update("")}
          >
            {t("Clear")}
          </button>
        </div>
      </div>
      <div>
        <Show when={searched() && results().length === 0}>
          <p class="tv-note">{t("No results found")}</p>
        </Show>
        <div class="tv-grid">
          <For each={results()}>{(item) => <TvCard item={item} key={`hit-${item.id}`} />}</For>
        </div>
      </div>
    </div>
  );
}
