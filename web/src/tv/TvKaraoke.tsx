import { useSearchParams } from "@solidjs/router";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
  untrack,
} from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { type BookSong, bookLabels, matches } from "../components/KaraokeBook";
import { loadLists, putInList, type SongRef } from "../components/KaraokeLists";
import { clock, hitLabels, listSong } from "../components/KaraokeSearch";
import type { HistorySong } from "../components/KaraokeStats";
import { OnlinePlayer } from "../components/OnlinePlayer";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { wishForRoom } from "../utils/karaokeRoom";
import {
  type ChosenSong,
  findVideos,
  type KaraokeHit,
  type KaraokeVideo,
  noteText,
  type SearchGroup,
  type SearchIn,
  SOURCE_NAMES,
  songName,
  songOf,
  useKaraokeSearch,
} from "../utils/karaokeSearch";
import { videoSource } from "../utils/karaokeVideo";
import { focusElement } from "./spatialNav";
import { TvKeys } from "./TvKeys";
import { useTv } from "./TvShell";

type Shelf = "book" | "lists" | "history" | "top";
type Kind = "all" | "notes" | "tracks" | "videos";
type Period = components["schemas"]["KaraokeTopPeriod"];
export type Song = {
  itemId?: number | null;
  url?: string | null;
  title: string;
  artist?: string | null;
  /** The song a video was found for: its lyrics are looked up by this name. */
  chosen?: ChosenSong;
  /** Found without a video: OK looks for one. */
  hit?: KaraokeHit;
  /** What a karaoke list keeps of it. */
  forList?: SongRef;
};
interface Row {
  song: Song;
  detail: string;
}

/** Songs drawn at a time: the remote walks every button on the page, so long lists grow. */
export const PAGE = 60;
const SWEEP_POLL_MS = 3000;

const focusKey = (key: string) =>
  queueMicrotask(() => {
    const el = document.querySelector<HTMLElement>(`[data-tv-key="${CSS.escape(key)}"]`);
    if (el) focusElement(el);
  });

/** Songs as large buttons; OK sings one. */
function Songs(props: {
  name: string;
  rows: Row[];
  onSing: (song: Song, key: string) => void;
  /** Songs drawn before "Show more"; [`PAGE`] when left out. */
  first?: number;
  /** There are more on the server: reads them, true when some came. */
  onMore?: () => Promise<boolean>;
}) {
  const { t } = useI18n();
  const [limit, setLimit] = createSignal(untrack(() => props.first) ?? PAGE);
  const more = async () => {
    const first = Math.min(limit(), props.rows.length);
    if (limit() >= props.rows.length && !(await props.onMore?.())) return;
    setLimit((n) => n + PAGE);
    focusKey(`${props.name}-${first}`);
  };
  return (
    <div class="tv-songs">
      <For each={props.rows.slice(0, limit())}>
        {(row, index) => {
          const key = () => `${props.name}-${index()}`;
          return (
            <button
              type="button"
              class="tv-song"
              data-tv-focus
              data-tv-key={key()}
              disabled={row.song.itemId == null && !row.song.url && !row.song.hit}
              onClick={() => props.onSing(row.song, key())}
            >
              <span class="title">{row.song.title}</span>
              <span class="meta">{row.detail}</span>
            </button>
          );
        }}
      </For>
      <Show when={props.rows.length > limit() || props.onMore}>
        <button
          type="button"
          class="tv-button"
          data-tv-focus
          data-tv-key={`${props.name}-more`}
          onClick={() => void more()}
        >
          {t("Show more")}
        </button>
      </Show>
    </div>
  );
}

const join = (parts: (string | null | undefined | false)[]) => parts.filter(Boolean).join(" · ");

/**
 * Karaoke in TV mode: the song book, the account's lists, what was sung and top lists, moved
 * through with a remote or a controller. "Open a room" opens a karaoke room with the next song.
 * "Add to list" puts the songs one presses in a list instead of singing them; lists are sorted
 * and cleared on the ordinary Karaoke page or in the apps.
 */
export default function TvKaraoke() {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const { playItem } = usePlayer();
  const [params, setParams] = useSearchParams();
  const [error, setError] = createSignal("");
  const [forRoom, setForRoom] = createSignal(false);

  const shelf = (): Shelf =>
    params.list === "lists" || params.list === "history" || params.list === "top"
      ? params.list
      : "book";
  const chooseShelf = (next: Shelf) => {
    setError("");
    setParams(
      { list: next === "book" ? undefined : next, open: undefined, videos: undefined },
      { replace: true },
    );
  };

  // A video plays over the page. The address is replaced, so Back in the list leaves the page.
  const video = createMemo(() => videoSource(params.play, params.title), undefined, {
    equals: (a, b) => a?.url === b?.url,
  });
  const [chosen, setChosen] = createSignal<{ url: string; song?: ChosenSong }>();
  let sungFrom: string | undefined;
  createEffect(
    on(
      video,
      (playing) => {
        if (playing) return;
        if (sungFrom) focusKey(sungFrom);
        else screenReady();
        sungFrom = undefined;
      },
      { defer: true },
    ),
  );
  const sing = (song: Song, key: string) => {
    if (forRoom()) {
      setForRoom(false);
      wishForRoom();
    }
    if (song.itemId != null)
      playItem({
        itemId: song.itemId,
        title: song.title,
        subtitle: song.artist ?? undefined,
        karaoke: true,
      });
    else if (song.url) {
      sungFrom = key;
      setChosen({ url: song.url, song: song.chosen });
      const title = song.artist ? `${song.artist} – ${song.title}` : song.title;
      setParams({ play: song.url, title }, { replace: true });
    }
  };

  const shelves: { value: Shelf; label: string }[] = [
    { value: "book", label: "Song book" },
    { value: "lists", label: "My lists" },
    { value: "history", label: "History" },
    { value: "top", label: "Top lists" },
  ];

  return (
    <div class="tv-karaoke">
      <div class="tv-actions">
        <For each={shelves}>
          {(s) => (
            <button
              type="button"
              class="tv-button"
              classList={{ primary: shelf() === s.value }}
              aria-pressed={shelf() === s.value}
              data-tv-focus
              data-tv-key={`shelf-${s.value}`}
              onClick={() => chooseShelf(s.value)}
            >
              {t(s.label)}
            </button>
          )}
        </For>
        <button
          type="button"
          class="tv-button"
          classList={{ primary: forRoom() }}
          aria-pressed={forRoom()}
          data-tv-focus
          data-tv-key="room"
          onClick={() => setForRoom(!forRoom())}
        >
          🎤 {t("Open a room")}
        </button>
      </div>
      <Show when={forRoom()}>
        <p role="status">{t("Choose the first song. The room opens with it.")}</p>
      </Show>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
      <Switch
        fallback={
          <Book
            choosing={params.videos !== undefined}
            // A step of its own, so Back returns to the results.
            onChoosing={() => setParams({ videos: "1" })}
            onSing={sing}
            onError={setError}
          />
        }
      >
        <Match when={shelf() === "lists"}>
          <Lists
            open={Number(params.open) || undefined}
            onOpen={(id) => setParams({ open: String(id) })}
            onSing={sing}
            onError={setError}
          />
        </Match>
        <Match when={shelf() === "history"}>
          <History onSing={sing} onError={setError} />
        </Match>
        <Match when={shelf() === "top"}>
          <Top onSing={sing} onError={setError} />
        </Match>
      </Switch>
      <Show when={video()} keyed>
        {(source) => (
          <OnlinePlayer
            tv
            source={source}
            song={chosen()?.url === source.url ? chosen()?.song : undefined}
            onClose={() => setParams({ play: undefined, title: undefined }, { replace: true })}
          />
        )}
      </Show>
    </div>
  );
}

interface ShelfProps {
  onSing: (song: Song, key: string) => void;
  onError: (message: string) => void;
}

/** A hit as a song to press. */
const hitSong = (hit: KaraokeHit): Song =>
  hit.itemId != null || hit.url
    ? {
        itemId: hit.itemId,
        url: hit.url,
        title: hit.title,
        artist: hit.artist,
        chosen: songOf(hit),
        forList: listSong(hit),
      }
    : { title: hit.title, artist: hit.artist, hit };

function Book(props: ShelfProps & { choosing: boolean; onChoosing: () => void }) {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const [songs, setSongs] = createSignal<BookSong[]>();
  const [sweeping, setSweeping] = createSignal(false);
  const [kind, setKind] = createSignal<Kind>("all");
  const [searching, setSearching] = createSignal(false);
  const [query, setText] = createSignal("");
  const search = useKaraokeSearch();
  const setQuery = (text: string) => {
    setText(text);
    if (!text.trim()) search.clear();
  };
  // The videos of a found song, to choose from.
  const [videos, setVideos] = createSignal<{ hit: KaraokeHit; list: KaraokeVideo[] }>();
  const [note, setNote] = createSignal("");
  let foundFrom = "";
  let finding = 0;
  // Songs pressed go to this list instead of being sung.
  const [adding, setAdding] = createSignal(false);
  const [lists, setLists] = createSignal<components["schemas"]["KaraokeList"][]>([]);
  const [target, setTarget] = createSignal<number | "new">("new");
  const readLists = async (keep?: number) => {
    const all = await loadLists();
    if (disposed) return;
    setLists(all);
    const wanted = keep ?? target();
    setTarget(all.some((l) => l.id === wanted) ? wanted : (all[0]?.id ?? "new"));
  };
  const toggleAdding = () => {
    setNote("");
    setAdding(!adding());
    if (adding()) void readLists();
  };
  let adds = Promise.resolve();
  const addToList = (song: Song) => {
    const what = song.forList;
    if (!what) return;
    // One at a time: two songs pressed quickly must not make two new lists.
    adds = adds.then(async () => {
      const made = target() === "new";
      const added = await putInList(t, target(), what);
      if (disposed) return;
      setNote(added.list ? `Added ${song.title} to ${added.list.name}.` : (added.problem ?? ""));
      if (added.list && made) await readLists(added.list.id);
    });
  };
  /** Sings the song, or puts it in the list. */
  const take = (song: Song, key: string) => {
    if (adding()) addToList(song);
    else props.onSing(song, key);
  };
  createEffect(
    on(
      () => props.choosing,
      (choosing) => {
        if (choosing) return;
        setVideos(undefined);
        if (foundFrom) focusKey(foundFrom);
        foundFrom = "";
      },
      { defer: true },
    ),
  );
  const press = async (song: Song, key: string) => {
    setNote("");
    if (!song.hit) {
      take(song, key);
      return;
    }
    const mine = ++finding;
    setNote("Searching…");
    const list = await findVideos(song.hit);
    // Something else was chosen or searched for meanwhile.
    if (disposed || mine !== finding) return;
    if (!list) setNote("Could not search here right now.");
    else if (list.length === 0) setNote("Found no video of this song.");
    else {
      setNote("");
      if (list.length === 1) take(videoSong(song.hit, list[0]), key);
      else {
        foundFrom = key;
        setVideos({ hit: song.hit, list });
        props.onChoosing();
        focusKey("video-0");
      }
    }
  };
  const videoSong = (hit: KaraokeHit, video: KaraokeVideo): Song => ({
    url: video.url,
    title: video.title,
    chosen: songOf(hit),
    forList: listSong(hit, video),
  });
  const startSearch = () => {
    finding += 1;
    setNote("");
    search.run(query());
  };
  const searchesOut = () => search.searchIn() !== "library" && search.sources().length > 0;
  const choices = () => ["all" as SearchIn, ...search.sources().map((s) => s.id as SearchIn)];
  let timer: number | undefined;
  let disposed = false;
  onCleanup(() => {
    disposed = true;
    window.clearTimeout(timer);
  });

  const load = async () => {
    const res = await client.GET("/api/v1/karaoke/book").catch(() => undefined);
    if (disposed) return;
    if (!res?.data) props.onError(t("Could not read the song book."));
    else {
      setSongs(res.data.songs);
      setSweeping(res.data.sweeping);
      if (res.data.sweeping) timer = window.setTimeout(() => void load(), SWEEP_POLL_MS);
    }
    screenReady();
  };
  void load();

  const rows = createMemo<Row[]>(() =>
    (songs() ?? [])
      .filter(
        (s) =>
          (kind() === "all" ||
            (kind() === "notes" && s.notes != null) ||
            (kind() === "tracks" && s.kind === "track") ||
            (kind() === "videos" && s.kind === "video")) &&
          matches(s, query()),
      )
      .map((s) => ({
        song: {
          itemId: s.itemId,
          url: s.url,
          title: s.title,
          artist: s.artist,
          forList: s.songKey ? { songKey: s.songKey } : { itemId: s.itemId ?? undefined },
        },
        detail: join([
          s.artist,
          s.album,
          s.kind === "video" && "YouTube",
          ...bookLabels(t, s).map((l) => l.text),
        ]),
      })),
  );
  const kinds: { value: Kind; label: string }[] = [
    { value: "all", label: "All songs" },
    { value: "notes", label: "With notes" },
    { value: "tracks", label: "From the library" },
    { value: "videos", label: "Videos" },
  ];

  const results = () => (
    <Show
      when={search.groups()}
      fallback={
        <Show
          when={rows().length > 0}
          fallback={
            <Show when={songs()}>
              {(all) => (
                <p class="tv-note">
                  {t(all().length > 0 ? "No songs match" : "Nothing to sing yet")}
                </p>
              )}
            </Show>
          }
        >
          <Songs name="song" rows={rows()} onSing={take} />
        </Show>
      }
    >
      {(groups) => (
        <div>
          <For each={groups().map((g) => g.source)}>
            {(source) => (
              <Found
                group={groups().find((g) => g.source === source) as SearchGroup}
                onSing={(song, key) => void press(song, key)}
              />
            )}
          </For>
        </div>
      )}
    </Show>
  );

  return (
    <>
      <div class="tv-actions">
        <button
          type="button"
          class="tv-button"
          classList={{ primary: searching() }}
          aria-pressed={searching()}
          data-tv-focus
          data-tv-key="find"
          onClick={() => {
            setSearching(!searching());
            setNote("");
            setQuery("");
          }}
        >
          🔍 {t("search")}
        </button>
        <For each={kinds}>
          {(k) => (
            <button
              type="button"
              class="tv-button"
              classList={{ primary: kind() === k.value }}
              aria-pressed={kind() === k.value}
              data-tv-focus
              data-tv-key={`kind-${k.value}`}
              onClick={() => setKind(k.value)}
            >
              {t(k.label)}
            </button>
          )}
        </For>
        <button
          type="button"
          class="tv-button"
          classList={{ primary: adding() }}
          aria-pressed={adding()}
          data-tv-focus
          data-tv-key="add"
          onClick={toggleAdding}
        >
          ＋ {t("Add to list")}
        </button>
      </div>
      <Show when={adding()}>
        <fieldset class="tv-actions" aria-label={t("Choose a list")}>
          <For each={lists()}>
            {(list) => (
              <button
                type="button"
                class="tv-button"
                classList={{ primary: target() === list.id }}
                aria-pressed={target() === list.id}
                data-tv-focus
                data-tv-key={`add-${list.id}`}
                onClick={() => setTarget(list.id)}
              >
                {list.name}
              </button>
            )}
          </For>
          <button
            type="button"
            class="tv-button"
            classList={{ primary: target() === "new" }}
            aria-pressed={target() === "new"}
            data-tv-focus
            data-tv-key="add-new"
            onClick={() => setTarget("new")}
          >
            {t("New list")}
          </button>
        </fieldset>
        <p class="tv-note">{t("Press the songs to put in the list.")}</p>
      </Show>
      <Show when={sweeping()}>
        <p class="tv-note" role="status">
          {t("Looking through the music folders for karaoke files and lyrics…")}
        </p>
      </Show>
      <Show when={searching() && search.sources().length > 0}>
        <fieldset class="tv-actions" aria-label={t("Where to search")}>
          <For each={choices()}>
            {(choice) => (
              <button
                type="button"
                class="tv-button"
                classList={{ primary: search.searchIn() === choice }}
                aria-pressed={search.searchIn() === choice}
                data-tv-focus
                data-tv-key={`source-${choice}`}
                onClick={() => search.choose(choice, query())}
              >
                {t(SOURCE_NAMES[choice])}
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
      <div classList={{ "tv-search": searching() }}>
        <Show when={searching()}>
          <div>
            <input
              type="search"
              value={query()}
              onInput={(e) => setQuery(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && searchesOut()) startSearch();
              }}
              placeholder={t("Search for a song or an artist")}
              aria-label={t("Search for a song or an artist")}
              data-tv-focus
              data-tv-key="input"
            />
            <TvKeys
              value={query()}
              onChange={setQuery}
              onSearch={searchesOut() ? startSearch : undefined}
            />
          </div>
        </Show>
        <Show when={props.choosing && videos()} fallback={results()}>
          {(found) => (
            <section class="tv-row">
              <h2>{t("Choose a video")}</h2>
              <p class="tv-note">{songName(found().hit)}</p>
              <Songs
                name="video"
                rows={found().list.map((video) => ({
                  song: videoSong(found().hit, video),
                  detail: join([
                    clock(video.durationMs),
                    video.fromUsdb && t("The video on USDB's page"),
                  ]),
                }))}
                onSing={take}
              />
            </section>
          )}
        </Show>
      </div>
    </>
  );
}

/** What one source found, or why it found nothing. */
export function Found(props: {
  group: SearchGroup;
  name?: string;
  onSing: (song: Song, key: string) => void;
}) {
  const { t } = useI18n();
  const rows = createMemo<Row[]>(() =>
    (props.group.hits ?? []).map((hit) => ({
      song: hitSong(hit),
      detail: join([
        hit.artist,
        hit.album,
        hit.usdb?.language,
        clock(hit.durationMs),
        ...hitLabels(t, hit).map((l) => l.text),
      ]),
    })),
  );
  return (
    <section class="tv-row" aria-busy={props.group.hits === undefined}>
      <h2>{props.name ?? t(SOURCE_NAMES[props.group.source])}</h2>
      <Show when={props.group.hits === undefined}>
        <p class="tv-note" role="status">
          {t("Searching…")}
        </p>
      </Show>
      <Show when={props.group.warning}>
        {(why) => <p class="tv-note">{t(noteText(props.group.source, why()))}</p>}
      </Show>
      <Show when={props.group.hits?.length === 0 && !props.group.warning}>
        <p class="tv-note">{t("No songs match")}</p>
      </Show>
      <Show when={rows().length > 0}>
        <Songs name={props.group.source} rows={rows()} first={10} onSing={props.onSing} />
      </Show>
    </section>
  );
}

function Lists(props: ShelfProps & { open?: number; onOpen: (id: number) => void }) {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const [lists, setLists] = createSignal<components["schemas"]["KaraokeList"][]>();
  const [detail, setDetail] = createSignal<components["schemas"]["KaraokeListDetail"]>();
  void loadLists().then((all) => {
    setLists(all);
    screenReady();
  });
  createEffect(
    on(
      () => props.open,
      async (id, before) => {
        setDetail(undefined);
        if (id === undefined) {
          // Back from a list: on to the list it was.
          if (before !== undefined) focusKey(`list-${before}`);
          return;
        }
        const res = await client
          .GET("/api/v1/karaoke/lists/{id}", { params: { path: { id } } })
          .catch(() => undefined);
        if (props.open !== id) return;
        if (!res?.data) {
          props.onError(t("Could not open the list."));
          return;
        }
        setDetail(res.data);
        focusKey("list-song-0");
      },
    ),
  );
  return (
    <Show
      when={props.open === undefined}
      fallback={
        <Show when={detail()}>
          {(list) => (
            <section class="tv-row">
              <h2>{list().name}</h2>
              <Show
                when={list().entries.length > 0}
                fallback={<p class="tv-note">{t("No songs yet. Add them from the song book.")}</p>}
              >
                <Songs
                  name="list-song"
                  rows={list().entries.map((s) => ({
                    song: s,
                    detail: join([s.artist, s.songKey && "YouTube"]),
                  }))}
                  onSing={props.onSing}
                />
              </Show>
            </section>
          )}
        </Show>
      }
    >
      <Show when={lists()}>
        {(all) => (
          <Show
            when={all().length > 0}
            fallback={
              <p class="tv-note">
                {t(
                  "Make a list for an evening and add songs to it from the song book. In a karaoke room, a phone puts a whole list in the room's queue.",
                )}
              </p>
            }
          >
            <div class="tv-songs">
              <For each={all()}>
                {(list) => (
                  <button
                    type="button"
                    class="tv-song"
                    data-tv-focus
                    data-tv-key={`list-${list.id}`}
                    onClick={() => props.onOpen(list.id)}
                  >
                    <span class="title">{list.name}</span>
                    <span class="meta">{t(`${list.songs} songs`)}</span>
                  </button>
                )}
              </For>
            </div>
          </Show>
        )}
      </Show>
    </Show>
  );
}

function History(props: ShelfProps) {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const [songs, setSongs] = createSignal<HistorySong[]>();
  const [next, setNext] = createSignal<number>();
  const load = async (before?: number) => {
    const res = await client
      .GET("/api/v1/karaoke/history", { params: { query: { before } } })
      .catch(() => undefined);
    if (!res?.data) {
      props.onError(t("Could not read the karaoke history."));
      return false;
    }
    const page = res.data;
    setSongs((all) => (before == null ? page.songs : [...(all ?? []), ...page.songs]));
    setNext(page.next ?? undefined);
    return page.songs.length > 0;
  };
  void load().then(screenReady);
  const rows = createMemo<Row[]>(() =>
    (songs() ?? []).map((s) => ({
      song: s,
      detail: join([
        new Date(s.sungAtMs).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" }),
        ...s.singers.filter((x) => x.score > 0).map((x) => `${x.name} ${x.score}`),
      ]),
    })),
  );
  return (
    <Show when={songs()}>
      <Show
        when={rows().length > 0}
        fallback={<p class="tv-note">{t("Songs you sing in a karaoke room show up here.")}</p>}
      >
        <Songs
          name="history"
          rows={rows()}
          onSing={props.onSing}
          onMore={next() == null ? undefined : () => load(next())}
        />
      </Show>
    </Show>
  );
}

function Top(props: ShelfProps) {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const [period, setPeriod] = createSignal<Period>("month");
  const [top, setTop] = createSignal<components["schemas"]["KaraokeTop"]>();
  createEffect(
    on(period, async (p) => {
      const res = await client
        .GET("/api/v1/karaoke/top", { params: { query: { period: p } } })
        .catch(() => undefined);
      if (period() !== p) return;
      if (res?.data) setTop(res.data);
      else props.onError(t("Could not read the top lists."));
      screenReady();
    }),
  );
  const periods: { value: Period; label: string }[] = [
    { value: "week", label: "This week" },
    { value: "month", label: "This month" },
    { value: "all", label: "All time" },
  ];
  const rows = (songs: components["schemas"]["KaraokeTopSong"][]): Row[] =>
    songs.map((s) => ({
      song: s,
      detail: `${t("Times sung")} ${s.times} · ${t("Best")} ${s.best}`,
    }));
  return (
    <>
      <div class="tv-actions">
        <For each={periods}>
          {(p) => (
            <button
              type="button"
              class="tv-button"
              classList={{ primary: period() === p.value }}
              aria-pressed={period() === p.value}
              data-tv-focus
              data-tv-key={`period-${p.value}`}
              onClick={() => setPeriod(p.value)}
            >
              {t(p.label)}
            </button>
          )}
        </For>
      </div>
      <Show when={top()}>
        {(data) => (
          <>
            <section class="tv-row">
              <h2>{t("Best singers")}</h2>
              <Show
                when={data().singers.length > 0}
                fallback={<p class="tv-note">{t("No one has sung yet")}</p>}
              >
                <ol class="tv-singers">
                  <For each={data().singers.slice(0, 5)}>
                    {(s) => (
                      <li>
                        <strong>{s.name}</strong> {t("Average")} {s.average} · {t("Best")} {s.best}
                      </li>
                    )}
                  </For>
                </ol>
              </Show>
            </section>
            <Show when={data().songs.length > 0}>
              <section class="tv-row">
                <h2>{t("Most sung")}</h2>
                <Songs name="most" rows={rows(data().songs)} onSing={props.onSing} />
              </section>
            </Show>
            <Show when={data().mine.length > 0}>
              <section class="tv-row">
                <h2>{t("My best songs")}</h2>
                <Songs name="mine" rows={rows(data().mine)} onSing={props.onSing} />
              </section>
            </Show>
          </>
        )}
      </Show>
    </>
  );
}
