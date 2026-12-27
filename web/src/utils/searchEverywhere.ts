import { createMemo, createSignal, onCleanup } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import { type KaraokeSource, type SearchGroup, SOURCE_NAMES } from "./karaokeSearch";
import { playableSources } from "./onlineSources";

export type SearchSource = components["schemas"]["SearchSource"];
type Status = components["schemas"]["SearchSourceStatus"];
type OnlineSource = components["schemas"]["OnlineSource"];

/** The places this app can ask, in the order it shows them; `webtv` is the odd one. */
const KARAOKE: Partial<Record<SearchSource, KaraokeSource>> = {
  karaokeLibrary: "library",
  karaokeUsdb: "usdb",
  karaokeSongs: "songs",
  karaokeYoutube: "youtube",
};

/** What one place found. */
export interface FoundIn {
  id: SearchSource;
  karaoke?: SearchGroup;
  /** `videos` is undefined while WebTV is being asked. */
  webtv?: { videos?: OnlineSource[]; warning?: string };
}

/** What a place is called: "Karaoke · USDB", "WebTV". */
export function placeName(t: (text: string) => string, id: SearchSource): string {
  const karaoke = KARAOKE[id];
  return karaoke ? `${t("Karaoke")} · ${t(SOURCE_NAMES[karaoke])}` : t("webtv");
}

/**
 * The part of the general search beside the libraries: karaoke and WebTV. The account chooses
 * the places. They are asked by `run`, not while someone types, since the words leave the
 * server; each shows when it answers.
 */
export function useSearchEverywhere() {
  const { t } = useI18n();
  const { hiddenSearchSources, setHiddenSearchSources } = useTheme();
  const [open, setOpen] = createSignal<SearchSource[]>([]);
  const [found, setFound] = createSignal<FoundIn[]>([]);
  const [searched, setSearched] = createSignal("");
  let request = new AbortController();
  onCleanup(() => request.abort());

  void client
    .GET("/api/v1/search/sources")
    .catch(() => undefined)
    .then((res) => {
      if (Array.isArray(res?.data))
        setOpen(
          (res.data as Status[])
            .filter((s) => s.available && (s.id === "webtv" || KARAOKE[s.id]))
            .map((s) => s.id),
        );
    });

  /** The places that can be asked, once the account's choice is known. */
  const places = createMemo(() => (hiddenSearchSources() ? open() : []));
  const isOn = (id: SearchSource) => !hiddenSearchSources()?.includes(id);

  const ask = async (id: SearchSource, q: string, signal: AbortSignal) => {
    const settle = (answer: FoundIn) => {
      if (!signal.aborted) setFound((all) => all.map((f) => (f.id === id ? answer : f)));
    };
    const source = KARAOKE[id];
    if (source) {
      const res = await client
        .GET("/api/v1/karaoke/search", { params: { query: { source, q } }, signal })
        .catch(() => undefined);
      settle({
        id,
        karaoke: res?.data
          ? { source, hits: res.data.results, warning: res.data.warning }
          : { source, hits: [], warning: { code: "failed", message: "" } },
      });
      return;
    }
    const res = await client
      .GET("/api/v1/online/search", {
        params: { query: { q } },
        signal: AbortSignal.any([signal, AbortSignal.timeout(120000)]),
      })
      .catch(() => undefined);
    settle({
      id,
      webtv: res?.data
        ? { videos: playableSources(res.data), warning: res.data.warning ?? undefined }
        : { videos: [], warning: apiErrorMessage(res?.error, t("onlineSearchError")) },
    });
  };
  const waiting = (id: SearchSource): FoundIn => {
    const source = KARAOKE[id];
    return source ? { id, karaoke: { source } } : { id, webtv: {} };
  };

  const clear = () => {
    request.abort();
    request = new AbortController();
    setFound([]);
    setSearched("");
  };
  const run = (text: string) => {
    clear();
    const q = text.trim().replace(/\s+/g, " ");
    const ids = places().filter(isOn);
    if (q.length < 2 || q.length > 160 || !/[\p{L}\p{N}]/u.test(q) || ids.length === 0) return;
    setSearched(q);
    setFound(ids.map(waiting));
    for (const id of ids) void ask(id, q, request.signal);
  };
  /** Turns a place on or off for the account, and in what is shown now. */
  const toggle = (id: SearchSource) => {
    const hidden = hiddenSearchSources() ?? [];
    if (isOn(id)) {
      setHiddenSearchSources([...hidden, id]);
      setFound((all) => all.filter((f) => f.id !== id));
      return;
    }
    setHiddenSearchSources(hidden.filter((h) => h !== id));
    if (!searched()) return;
    setFound((all) =>
      places().flatMap((p) => (p === id ? [waiting(id)] : all.filter((f) => f.id === p))),
    );
    void ask(id, searched(), request.signal);
  };

  return { places, isOn, toggle, found, searched, run, clear };
}
