import { createMemo, createResource, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { AddToList, loadLists } from "./KaraokeLists";
import { type BadgeLabel, BadgeList, lyricsLabel, notesLabels } from "./KaraokeMarks";
import { Button, EmptyState, SegmentedControl, Select } from "./ui";

export type BookSong = components["schemas"]["BookSong"];
type Show_ = "all" | "notes" | "tracks" | "videos";
type Sort = "az" | "sung" | "best" | "recent";

/** How often the list is read again while the server looks through the music folders. */
const SWEEP_POLL_MS = 3000;

/** The badges of a song in the book: where its notes and lyrics come from, and more. */
export function bookLabels(t: (s: string) => string, song: BookSong): BadgeLabel[] {
  const out = notesLabels(t, song.notes ?? undefined);
  const lyrics = lyricsLabel(t, song.lyrics ?? undefined);
  if (lyrics) out.push(lyrics);
  if (song.backing)
    out.push({ text: t("Backing track"), title: t("The voice is separated from the music") });
  if (song.bestScore != null)
    out.push({ text: t(`Best score ${song.bestScore}`), title: t("Sung here before") });
  return out;
}

/** Whether `song` matches every word of `query` (title, artist, album or edition). */
export function matches(song: BookSong, query: string): boolean {
  // "Artist - title" is searched as its words.
  const words = query
    .toLowerCase()
    .split(/\s+/)
    .filter((w) => /[\p{L}\p{N}]/u.test(w));
  if (words.length === 0) return true;
  const text = [song.title, song.artist, song.album, song.notes?.edition]
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
  return words.every((w) => text.includes(w));
}

function sorted(songs: BookSong[], sort: Sort): BookSong[] {
  const list = [...songs];
  if (sort === "sung") list.sort((a, b) => b.scores - a.scores);
  else if (sort === "best") list.sort((a, b) => (b.bestScore ?? -1) - (a.bestScore ?? -1));
  else if (sort === "recent") list.sort((a, b) => (b.lastSungMs ?? 0) - (a.lastSungMs ?? 0));
  return list;
}

/**
 * Karaoke K7 Y6b: the song book on the Karaoke page. Every song that can be sung, the library's tracks
 * and videos someone played, with where its notes come from (USDB, SingStar or another
 * edition, an upload, the separated voice), searched and sorted here.
 */
export function KaraokeBook(props: {
  admin?: boolean;
  /** The words to filter by, from a search field outside; without it the book has its own. */
  query?: string;
  /** Called just before a song starts. */
  onSing?: () => void;
  /** Plays a video in WebTV's player. */
  onSingVideo: (url: string, title: string) => void;
}) {
  const { t } = useI18n();
  const { playItem } = usePlayer();
  const [book, setBook] = createSignal<components["schemas"]["SongBook"]>();
  const [error, setError] = createSignal("");
  const [typed, setQuery] = createSignal("");
  const query = () => props.query ?? typed();
  const [show, setShow] = createSignal<Show_>("all");
  const [sort, setSort] = createSignal<Sort>("az");
  let timer: number | undefined;
  let disposed = false;
  onCleanup(() => {
    disposed = true;
    window.clearTimeout(timer);
  });

  const load = async (sweep = false) => {
    window.clearTimeout(timer);
    const res = sweep
      ? await client.POST("/api/v1/karaoke/book/sweep").catch(() => undefined)
      : await client.GET("/api/v1/karaoke/book").catch(() => undefined);
    if (disposed) return;
    if (!res?.data) {
      setError(t("Could not read the song book."));
      return;
    }
    setError("");
    setBook(res.data);
    if (res.data.sweeping) timer = window.setTimeout(() => void load(), SWEEP_POLL_MS);
  };
  onMount(() => void load());

  const songs = createMemo(() => {
    const all = book()?.songs ?? [];
    const kind = show();
    const shown = all.filter(
      (s) =>
        (kind === "all" ||
          (kind === "notes" && s.notes != null) ||
          (kind === "tracks" && s.kind === "track") ||
          (kind === "videos" && s.kind === "video")) &&
        matches(s, query()),
    );
    return sorted(shown, sort());
  });

  // Karaoke K7 Y6c: the account's lists, for "Add to list" on each song.
  const [lists, { refetch: refetchLists }] = createResource(loadLists);
  const sing = (song: BookSong) => {
    props.onSing?.();
    if (song.kind === "track" && song.itemId != null) {
      playItem({
        itemId: song.itemId,
        title: song.title,
        subtitle: song.artist ?? undefined,
        karaoke: true,
      });
    } else if (song.url) {
      props.onSingVideo(song.url, song.artist ? `${song.artist} – ${song.title}` : song.title);
    }
  };

  const field = {
    flex: "1 1 220px",
    "min-width": "0",
    padding: "9px 12px",
    "border-radius": "var(--radius-md)",
    border: "1px solid var(--border)",
    background: "var(--bg-surface)",
    color: "var(--text-primary)",
    "font-size": "14px",
  } as const;

  return (
    <section aria-label={t("Song book")}>
      <div
        style={{
          display: "flex",
          gap: "10px",
          "flex-wrap": "wrap",
          "align-items": "center",
          "margin-bottom": "12px",
        }}
      >
        <Show when={props.query === undefined}>
          <input
            type="search"
            aria-label={t("Search the song book")}
            placeholder={t("Search the song book")}
            value={typed()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            maxlength={120}
            style={field}
          />
        </Show>
        <Select
          size="sm"
          aria-label={t("Sort by")}
          value={sort()}
          onChange={(e) => setSort(e.currentTarget.value as Sort)}
          options={[
            { value: "az", label: t("Artist and title") },
            { value: "sung", label: t("Most sung") },
            { value: "best", label: t("Best score") },
            { value: "recent", label: t("Recently sung") },
          ]}
        />
      </div>
      <div style={{ "margin-bottom": "14px" }}>
        <SegmentedControl
          size="sm"
          ariaLabel={t("Show")}
          value={show()}
          onChange={setShow}
          options={[
            { value: "all", label: t("All songs") },
            { value: "notes", label: t("With notes") },
            { value: "tracks", label: t("From the library") },
            { value: "videos", label: t("Videos") },
          ]}
        />
      </div>

      <Show when={book()?.sweeping}>
        <p role="status" style={{ color: "var(--text-secondary)", "font-size": "13px" }}>
          {t("Looking through the music folders for karaoke files and lyrics…")}
        </p>
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger, #f87171)" }}>
          {error()}
        </p>
      </Show>

      <Show
        when={songs().length > 0}
        fallback={
          <Show when={book()} fallback={<EmptyState title={t("Song book")} loading={!error()} />}>
            <Show
              when={(book()?.songs.length ?? 0) > 0}
              fallback={
                <EmptyState
                  title={t("Nothing to sing yet")}
                  text={t(
                    "Songs show up here when MBL finds a karaoke file or lyrics beside a track, or when a video you played gets lyrics or a karaoke file.",
                  )}
                />
              }
            >
              <EmptyState title={t("No songs match")} />
            </Show>
          </Show>
        }
      >
        <p style={{ color: "var(--text-secondary)", "font-size": "13px", margin: "0 0 8px" }}>
          {t(`${songs().length} songs`)}
        </p>
        <ul style={{ margin: 0, padding: 0, "list-style": "none" }}>
          <For each={songs()}>
            {(song) => (
              <li
                style={{
                  display: "flex",
                  gap: "12px",
                  "align-items": "center",
                  padding: "10px 0",
                  "border-bottom": "1px solid var(--border)",
                }}
              >
                <div style={{ flex: "1 1 auto", "min-width": "0" }}>
                  <div style={{ "font-weight": "600", "overflow-wrap": "anywhere" }}>
                    {song.title}
                  </div>
                  <div
                    style={{
                      color: "var(--text-secondary)",
                      "font-size": "13px",
                      margin: "2px 0 6px",
                    }}
                  >
                    {[song.artist, song.album, song.kind === "video" ? "YouTube" : undefined]
                      .filter(Boolean)
                      .join(" · ")}
                  </div>
                  <BadgeList labels={bookLabels(t, song)} />
                </div>
                <div
                  style={{
                    display: "flex",
                    gap: "6px",
                    "flex-wrap": "wrap",
                    "justify-content": "flex-end",
                  }}
                >
                  <Button size="sm" onClick={() => sing(song)}>
                    {t("Sing")}
                  </Button>
                  <AddToList
                    song={
                      song.kind === "video"
                        ? { songKey: song.songKey ?? undefined }
                        : { itemId: song.itemId ?? undefined }
                    }
                    lists={lists() ?? []}
                    onAdded={() => void refetchLists()}
                  />
                </div>
              </li>
            )}
          </For>
        </ul>
      </Show>

      <Show when={props.admin}>
        <div style={{ "margin-top": "16px" }}>
          <Button
            variant="ghost"
            size="sm"
            disabled={book()?.sweeping}
            onClick={() => void load(true)}
          >
            {t("Look through the music folders again")}
          </Button>
        </div>
      </Show>
    </section>
  );
}
