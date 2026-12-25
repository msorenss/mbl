import { createSignal, onCleanup } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";

export type KaraokeSource = components["schemas"]["KaraokeSource"];
export type KaraokeHit = components["schemas"]["KaraokeHit"];
export type KaraokeVideo = components["schemas"]["KaraokeVideo"];
export type KaraokeNote = components["schemas"]["KaraokeSearchNote"];
export type ChosenSong = components["schemas"]["ChosenSong"];
type SourceStatus = components["schemas"]["KaraokeSourceStatus"];
/** Where to look: one source, or all that are open at once. */
export type SearchIn = "all" | KaraokeSource;

/** The sources this page knows, in the order it shows them; others are left out. */
const KNOWN: readonly KaraokeSource[] = ["library", "usdb", "songs", "youtube"];
const REMEMBERED = "mbl.karaokeSearchIn";

/** What each choice is called; USDB and YouTube are names. */
export const SOURCE_NAMES: Record<SearchIn, string> = {
  all: "Everywhere",
  library: "Song book",
  usdb: "USDB",
  songs: "Songs with lyrics",
  youtube: "YouTube",
};

/** One source's part of the results. */
export interface SearchGroup {
  source: KaraokeSource;
  /** Undefined while the source is being asked. */
  hits?: KaraokeHit[];
  warning?: KaraokeNote | null;
}

function remembered(): SearchIn {
  try {
    const saved = localStorage.getItem(REMEMBERED);
    return KNOWN.find((s) => s === saved) ?? "all";
  } catch {
    return "all";
  }
}

/** Why a source has nothing to show, in words for the person searching. */
export function noteText(source: KaraokeSource, note: KaraokeNote): string {
  switch (note.code) {
    case "notConfigured":
      if (source === "usdb")
        return "An admin can connect a USDB account under Server settings, Libraries & metadata.";
      if (source === "songs")
        return "An admin has to turn on WebTV, YouTube and online lyrics before songs can be found here.";
      return "An admin has to turn on WebTV and YouTube before videos can be found here.";
    case "adminOnly":
      return "This account can only search the song book.";
    case "rateLimited":
      return "Too many searches right now. Try again in a minute.";
    case "timeout":
      return "It took too long, so some songs may be missing.";
    default:
      return "Could not search here right now.";
  }
}

/** "Artist – Title". */
export const songName = (song: { title: string; artist?: string | null }) =>
  song.artist ? `${song.artist} – ${song.title}` : song.title;

/** The song behind a hit, when it is known by name: its lyrics are looked up by that. */
export function songOf(hit: KaraokeHit): ChosenSong | undefined {
  if (hit.source === "youtube" || !hit.artist) return undefined;
  return { artist: hit.artist, title: hit.title, usdbId: hit.usdb?.id };
}

/** Videos of a song found without one, the best first; undefined when the search failed. */
export async function findVideos(hit: KaraokeHit): Promise<KaraokeVideo[] | undefined> {
  const res = await client
    .GET("/api/v1/karaoke/search/videos", {
      params: { query: { artist: hit.artist ?? "", title: hit.title, usdbId: hit.usdb?.id } },
    })
    .catch(() => undefined);
  return res?.data;
}

/**
 * The karaoke search: which sources there are, which is chosen (remembered on this device) and
 * the results, one group per source. Each source is asked by itself, so a slow one holds up
 * nothing but its own group.
 */
export function useKaraokeSearch() {
  const [sources, setSources] = createSignal<SourceStatus[]>([]);
  const [searchIn, setSearchIn] = createSignal<SearchIn>(remembered());
  const [groups, setGroups] = createSignal<SearchGroup[]>();
  /** The words the groups are for. */
  const [searched, setSearched] = createSignal("");
  let turn = 0;
  onCleanup(() => {
    turn += 1;
  });

  void client
    .GET("/api/v1/karaoke/search/sources")
    .catch(() => undefined)
    .then((res) => {
      if (Array.isArray(res?.data))
        setSources(
          KNOWN.flatMap((id) => (res.data as SourceStatus[]).filter((source) => source.id === id)),
        );
    });

  const clear = () => {
    turn += 1;
    setGroups(undefined);
    setSearched("");
  };

  const run = (text: string) => {
    const q = text.trim().replace(/\s+/g, " ");
    clear();
    if (!/[\p{L}\p{N}]/u.test(q)) return;
    const mine = turn;
    const chosen = searchIn();
    const ask = sources()
      .filter((s) => (chosen === "all" ? s.available : s.id === chosen))
      .map((s) => s.id);
    setSearched(q);
    setGroups(ask.map((source) => ({ source })));
    for (const source of ask) {
      void client
        .GET("/api/v1/karaoke/search", { params: { query: { source, q } } })
        .catch(() => undefined)
        .then((res) => {
          if (mine !== turn) return;
          const answer: SearchGroup = res?.data
            ? { source, hits: res.data.results, warning: res.data.warning }
            : { source, hits: [], warning: { code: "failed", message: "" } };
          setGroups((all) => all?.map((g) => (g.source === source ? answer : g)));
        });
    }
  };

  /** Changes where to look, and looks there for `text` when something was searched for. */
  const choose = (next: SearchIn, text: string) => {
    setSearchIn(next);
    try {
      localStorage.setItem(REMEMBERED, next);
    } catch {
      // Not remembered, then.
    }
    if (searched() && next !== "library") run(text);
    else clear();
  };

  /** Changes a hit after something was found or saved for it. */
  const update = (hit: KaraokeHit, change: Partial<KaraokeHit>) =>
    setGroups((all) =>
      all?.map((g) => ({ ...g, hits: g.hits?.map((h) => (h === hit ? { ...h, ...change } : h)) })),
    );

  return { sources, searchIn, choose, groups, searched, run, clear, update };
}
