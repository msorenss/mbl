import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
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
import { KaraokeBook } from "./KaraokeBook";
import { AddToList, loadLists, type SongRef } from "./KaraokeLists";
import { type BadgeLabel, BadgeList, lyricsLabel, notesLabels } from "./KaraokeMarks";
import type { UsdbFile } from "./player/UsdbOffer";
import { Button, SegmentedControl } from "./ui";

/** Hits shown per source when several are searched at once. */
const FIRST = 6;

/** What is known about a hit: its notes, lyrics, backing track and USDB's facts. */
export function hitLabels(t: (s: string) => string, hit: KaraokeHit): BadgeLabel[] {
  const out = notesLabels(t, hit.notes ?? undefined);
  if (hit.source === "usdb" && !hit.notes)
    out.push({
      text: hit.usdb?.edition || t("Karaoke file"),
      title: t("USDB has a karaoke file for this song"),
    });
  if (hit.source !== "library" && hit.itemId != null)
    out.push({ text: t("In your library"), title: t("A track with this artist and title") });
  const lyrics = lyricsLabel(t, hit.lyrics ?? undefined);
  if (lyrics) out.push(lyrics);
  if (hit.usdb?.golden)
    out.push({ text: t("Golden notes"), title: t("Notes that give extra points") });
  if (hit.backing)
    out.push({ text: t("Backing track"), title: t("The voice is separated from the music") });
  if (hit.bestScore != null)
    out.push({ text: t(`Best score ${hit.bestScore}`), title: t("Sung here before") });
  return out;
}

type Lists = Pick<Parameters<typeof AddToList>[0], "lists" | "onAdded">;

/** A hit or one of its videos as a song for a list; undefined when no video is known. */
export function listSong(hit: KaraokeHit, video?: KaraokeVideo): SongRef | undefined {
  if (!video && hit.itemId != null) return { itemId: hit.itemId };
  const songKey = video?.songKey ?? hit.songKey;
  if (!songKey) return undefined;
  // The song's name, not the video's; a video found on YouTube has only its own.
  return { songKey, title: hit.title, artist: hit.artist ?? undefined };
}

/** 169000 → "2:49". */
export function clock(ms: number | null | undefined): string | undefined {
  if (!ms) return undefined;
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

const line = {
  display: "flex",
  gap: "12px",
  "align-items": "center",
  "flex-wrap": "wrap",
  padding: "10px 0",
  "border-bottom": "1px solid var(--border)",
} as const;
const quiet = { color: "var(--text-secondary)", "font-size": "13px" } as const;
const plain = { margin: 0, padding: 0, "list-style": "none" } as const;

/**
 * The Karaoke page's search: one field, and a choice of where to look (the song book, USDB,
 * songs with lyrics, YouTube, or all of them). Typing filters the song book; Search asks the
 * others, and each shows its songs when it answers.
 */
export function KaraokeSearch(props: {
  admin?: boolean;
  /** Called just before a song starts. */
  onSing?: () => void;
  /** Plays a video; `file`: USDB's file for it, when the video does not have it yet. */
  onSingVideo: (url: string, title: string, file?: UsdbFile, song?: ChosenSong) => void;
}) {
  const { t } = useI18n();
  const { playItem } = usePlayer();
  const search = useKaraokeSearch();
  const [query, setQuery] = createSignal("");
  // With "Always use USDB's karaoke file" on, the server fetches it: nothing to offer.
  const [usdb] = createResource(
    () => props.admin,
    async () => (await client.GET("/api/v1/system/usdb").catch(() => undefined))?.data,
  );

  const [lists, { refetch }] = createResource(loadLists);

  const singVideo = (hit: KaraokeHit, url: string, title: string) => {
    props.onSing?.();
    const from = hit.usdb;
    const offer =
      props.admin && from && usdb()?.automatic === false && hit.notes?.usdbId !== from.id;
    props.onSingVideo(
      url,
      title,
      offer
        ? {
            id: from.id,
            name: songName(hit),
            edition: from.edition,
            onSaved: () =>
              search.update(hit, {
                notes: { source: "usdb", usdbId: from.id, edition: from.edition },
              }),
          }
        : undefined,
      songOf(hit),
    );
  };
  const sing = (hit: KaraokeHit) => {
    if (hit.itemId == null) return;
    props.onSing?.();
    playItem({
      itemId: hit.itemId,
      title: hit.title,
      subtitle: hit.artist ?? undefined,
      karaoke: true,
    });
  };

  const bookChosen = () => search.searchIn() === "library" || search.searchIn() === "all";
  const options = () => [
    { value: "all" as SearchIn, label: t(SOURCE_NAMES.all) },
    ...search.sources().map((s) => ({ value: s.id as SearchIn, label: t(SOURCE_NAMES[s.id]) })),
  ];

  return (
    <div>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          // The song book is filtered while typing.
          if (search.searchIn() !== "library") search.run(query());
        }}
        style={{ display: "flex", gap: "10px", "flex-wrap": "wrap", "margin-bottom": "12px" }}
      >
        <input
          type="search"
          aria-label={t("Search for a song or an artist")}
          placeholder={t("Search for a song or an artist")}
          value={query()}
          onInput={(e) => {
            setQuery(e.currentTarget.value);
            if (!e.currentTarget.value.trim()) search.clear();
          }}
          maxlength={120}
          style={{
            flex: "1 1 220px",
            "min-width": "0",
            padding: "9px 12px",
            "border-radius": "var(--radius-md)",
            border: "1px solid var(--border)",
            background: "var(--bg-surface)",
            color: "var(--text-primary)",
            "font-size": "14px",
          }}
        />
        <Show when={search.searchIn() !== "library" && search.sources().length > 0}>
          <Button type="submit" variant="primary" disabled={!query().trim()}>
            {t("search")}
          </Button>
        </Show>
      </form>
      <Show when={search.sources().length > 0}>
        <div style={{ "margin-bottom": "14px" }}>
          <SegmentedControl
            size="sm"
            ariaLabel={t("Where to search")}
            value={search.searchIn()}
            onChange={(next: SearchIn) => search.choose(next, query())}
            options={options()}
          />
        </div>
      </Show>

      <Show
        when={search.groups()}
        fallback={
          <Show when={!bookChosen()}>
            <p style={quiet}>{t("Type a song or an artist and press Search.")}</p>
          </Show>
        }
      >
        {(groups) => (
          <For each={groups().map((g) => g.source)}>
            {(source) => (
              <Group
                group={groups().find((g) => g.source === source) as SearchGroup}
                alone={groups().length === 1}
                lists={lists() ?? []}
                onAdded={() => void refetch()}
                onSing={sing}
                onSingVideo={singVideo}
              />
            )}
          </For>
        )}
      </Show>
      {/* Kept behind the results with its filters. */}
      <div style={{ display: search.groups() || !bookChosen() ? "none" : undefined }}>
        <KaraokeBook
          admin={props.admin}
          query={query()}
          onSing={props.onSing}
          onSingVideo={props.onSingVideo}
        />
      </div>
    </div>
  );
}

export function Group(
  props: Lists & {
    group: SearchGroup;
    /** The heading, when the source's own name is not enough. */
    name?: string;
    /** The only source searched: all its hits are shown. */
    alone: boolean;
    onSing: (hit: KaraokeHit) => void;
    onSingVideo: (hit: KaraokeHit, url: string, title: string) => void;
  },
) {
  const { t } = useI18n();
  const [all, setAll] = createSignal(false);
  const hits = () => props.group.hits ?? [];
  const shown = () => (props.alone || all() ? hits() : hits().slice(0, FIRST));
  const name = () => props.name ?? t(SOURCE_NAMES[props.group.source]);
  return (
    <section
      aria-label={name()}
      aria-busy={props.group.hits === undefined}
      style={{ "margin-bottom": "24px" }}
    >
      <h2 style={{ margin: "0 0 4px", "font-size": "17px" }}>{name()}</h2>
      <Show when={props.group.hits === undefined}>
        <p role="status" style={quiet}>
          {t("Searching…")}
        </p>
      </Show>
      <Show when={props.group.warning}>
        {(note) => (
          <p role="status" style={quiet}>
            {t(noteText(props.group.source, note()))}
          </p>
        )}
      </Show>
      <Show when={props.group.hits?.length === 0 && !props.group.warning}>
        <p style={quiet}>{t("No songs match")}</p>
      </Show>
      <ul style={plain}>
        <For each={shown()}>
          {(hit) => (
            <Hit
              hit={hit}
              lists={props.lists}
              onAdded={props.onAdded}
              onSing={props.onSing}
              onSingVideo={props.onSingVideo}
            />
          )}
        </For>
      </ul>
      <Show when={shown().length < hits().length}>
        <Button variant="ghost" size="sm" onClick={() => setAll(true)}>
          {t(`Show all ${hits().length} songs`)}
        </Button>
      </Show>
    </section>
  );
}

function Hit(
  props: Lists & {
    hit: KaraokeHit;
    onSing: (hit: KaraokeHit) => void;
    onSingVideo: (hit: KaraokeHit, url: string, title: string) => void;
  },
) {
  const { t } = useI18n();
  const [videos, setVideos] = createSignal<KaraokeVideo[]>();
  const [finding, setFinding] = createSignal(false);
  const [note, setNote] = createSignal("");
  /** The song's only video; several are shown to choose from. */
  const find = async (): Promise<KaraokeVideo | undefined> => {
    if (finding()) return undefined;
    setFinding(true);
    setNote("");
    const found = await findVideos(props.hit);
    setFinding(false);
    if (!found) setNote(t("Could not search here right now."));
    else if (found.length === 0) setNote(t("Found no video of this song."));
    else if (found.length > 1) setVideos(found);
    return found?.length === 1 ? found[0] : undefined;
  };
  const findAndSing = async () => {
    const video = await find();
    if (video) props.onSingVideo(props.hit, video.url, video.title);
  };
  const findForList = async () => {
    const video = await find();
    return video && listSong(props.hit, video);
  };
  return (
    <li style={line}>
      <div style={{ flex: "1 1 260px", "min-width": "0" }}>
        <div style={{ "font-weight": "600", "overflow-wrap": "anywhere" }}>{props.hit.title}</div>
        <div style={{ ...quiet, margin: "2px 0 6px" }}>
          {[
            props.hit.artist,
            props.hit.album,
            props.hit.usdb?.language,
            props.hit.usdb?.year,
            clock(props.hit.durationMs),
          ]
            .filter(Boolean)
            .join(" · ")}
        </div>
        <BadgeList labels={hitLabels(t, props.hit)} />
        <Show when={note()}>
          <p role="status" style={{ margin: "6px 0 0", "font-size": "13px" }}>
            {note()}
          </p>
        </Show>
      </div>
      <div style={{ display: "flex", gap: "6px", "flex-wrap": "wrap" }}>
        <Show when={props.hit.itemId != null}>
          <Button size="sm" onClick={() => props.onSing(props.hit)}>
            {t("Sing")}
          </Button>
        </Show>
        <Show
          when={props.hit.url}
          fallback={
            <Show when={props.hit.itemId == null && !videos()}>
              <Button size="sm" variant="secondary" disabled={finding()} onClick={findAndSing}>
                {finding() ? t("Searching…") : t("Find video")}
              </Button>
            </Show>
          }
        >
          {(url) => (
            <Button
              size="sm"
              variant={props.hit.itemId == null ? "primary" : "secondary"}
              onClick={() =>
                props.onSingVideo(
                  props.hit,
                  url(),
                  props.hit.source === "youtube" ? props.hit.title : songName(props.hit),
                )
              }
            >
              {t(props.hit.itemId == null ? "Sing" : "Play video")}
            </Button>
          )}
        </Show>
        <Show when={!videos()}>
          <AddToList
            song={listSong(props.hit) ?? findForList}
            lists={props.lists}
            onAdded={props.onAdded}
          />
        </Show>
      </div>
      <Show when={videos()}>
        {(list) => (
          <ul aria-label={t("Choose a video")} style={{ ...plain, flex: "1 0 100%" }}>
            <For each={list()}>
              {(video) => (
                <li
                  style={{
                    display: "flex",
                    gap: "10px",
                    "align-items": "center",
                    padding: "4px 0",
                  }}
                >
                  <Button
                    size="sm"
                    variant="secondary"
                    aria-label={`${t("Sing")}: ${video.title}`}
                    onClick={() => props.onSingVideo(props.hit, video.url, video.title)}
                  >
                    {t("Sing")}
                  </Button>
                  <span style={{ flex: 1, "min-width": "0", "overflow-wrap": "anywhere" }}>
                    {video.title}
                    <span style={quiet}>
                      {[
                        "",
                        clock(video.durationMs),
                        video.fromUsdb ? t("The video on USDB's page") : undefined,
                      ]
                        .filter((part) => part !== undefined)
                        .join(" · ")}
                    </span>
                  </span>
                  <AddToList
                    song={listSong(props.hit, video) as SongRef}
                    lists={props.lists}
                    onAdded={props.onAdded}
                  />
                </li>
              )}
            </For>
          </ul>
        )}
      </Show>
    </li>
  );
}
