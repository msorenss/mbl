import { createSignal, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";

export type SongMarks = components["schemas"]["SongMarks"];

const MAX_LOOKUP = 100;

/** The 11-character YouTube video id in a page address, as the server reads it. */
export function youtubeVideoId(raw: string): string | undefined {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return undefined;
  }
  const host = url.hostname.replace(/^(www\.|m\.|music\.)/, "");
  let id: string | null | undefined;
  if (host === "youtu.be") id = url.pathname.split("/")[1];
  else if (host === "youtube.com" || host === "youtube-nocookie.com") {
    id =
      url.pathname === "/watch"
        ? url.searchParams.get("v")
        : url.pathname.match(/^\/(?:shorts|live|embed)\/([^/?#]+)/)?.[1];
  }
  return id && /^[A-Za-z0-9_-]{11}$/.test(id) ? id : undefined;
}

/**
 * Karaoke K7 Y6a: what MBL already has for the videos in a list (a karaoke file, lyrics, a
 * separated voice, a best score, a USDB file). One request per list, after it is shown, so
 * searching is no slower; the marks appear when the answer comes.
 */
export function useSongMarks() {
  const [marks, setMarks] = createSignal<Map<string, SongMarks>>(new Map());
  let asked = new Set<string>();
  let turn = 0;
  /** Forget what was looked up (a new search). */
  const reset = () => {
    turn += 1;
    asked = new Set();
    setMarks(new Map());
  };
  /** Looks up the videos among `urls` not asked about yet. */
  const lookup = async (urls: string[]) => {
    const fresh = [...new Set(urls)].filter((url) => {
      const id = youtubeVideoId(url);
      if (!id || asked.has(id)) return false;
      asked.add(id);
      return true;
    });
    if (fresh.length === 0) return;
    const mine = turn;
    for (let start = 0; start < fresh.length; start += MAX_LOOKUP) {
      const res = await client
        .POST("/api/v1/online/songs/lookup", {
          body: { urls: fresh.slice(start, start + MAX_LOOKUP) },
        })
        .catch(() => undefined);
      if (mine !== turn || !res?.data) return;
      const found = res.data.songs;
      if (found.length === 0) continue;
      setMarks((previous) => {
        const next = new Map(previous);
        for (const song of found) next.set(song.songKey, song);
        return next;
      });
    }
  };
  /** The marks for a page address, when it is a video MBL has something for. */
  const marksFor = (url: string) => {
    const id = youtubeVideoId(url);
    return id ? marks().get(`youtube:${id}`) : undefined;
  };
  return { lookup, marksFor, reset };
}

export type NotesFrom = components["schemas"]["NotesFrom"];
export type LyricsFrom = components["schemas"]["LyricsFrom"];
export type BadgeLabel = { text: string; title: string };
type T = (text: string) => string;

/** Where the notes come from (USDB, an upload, a file in the folder, the separated voice),
 *  and the game or pack the file names ("SingStar 80s"). */
export function notesLabels(t: T, notes: NotesFrom | undefined): BadgeLabel[] {
  if (!notes) return [];
  const out: BadgeLabel[] = [];
  switch (notes.source) {
    case "usdb":
      out.push({
        text: "USDB",
        title: t("From USDB, the UltraStar song database"),
      });
      break;
    case "upload":
      out.push({ text: t("Uploaded"), title: t("A karaoke file uploaded by an admin") });
      break;
    case "folder":
      out.push({ text: t("From the folder"), title: t("The karaoke file lay beside the song") });
      break;
    case "voice":
      out.push(
        notes.madeWithAi
          ? {
              text: t("Made with AI"),
              title: t("Notes made with AI: they can be wrong, and the points are no high score."),
            }
          : {
              text: t("Notes from the voice"),
              title: t("MBL found the notes in the separated voice"),
            },
      );
      break;
    default:
      out.push({ text: t("Karaoke file"), title: t("Notes to sing for points") });
  }
  const edition = notes.edition?.trim();
  if (edition)
    out.push({
      text: edition.length > 32 ? `${edition.slice(0, 31)}…` : edition,
      title: t("The game or pack the karaoke file comes from"),
    });
  return out;
}

/** Synced or plain lyrics, and where they come from. */
export function lyricsLabel(t: T, lyrics: LyricsFrom | undefined): BadgeLabel | undefined {
  if (!lyrics) return undefined;
  const from =
    lyrics.source === "karaoke"
      ? t("Syllables from the karaoke file")
      : lyrics.source === "lrc"
        ? t("From an LRC file beside the song")
        : lyrics.source === "karalyr"
          ? t("Lyrics from Karalyr")
          : lyrics.source === "lrclib"
            ? t("Lyrics from LRCLIB")
            : t("Found online");
  return { text: lyrics.synced ? t("Synced lyrics") : t("Lyrics"), title: from };
}

const badge = {
  "font-size": "11px",
  "font-weight": "600",
  padding: "3px 8px",
  "border-radius": "var(--radius-sm)",
  background: "rgba(168, 85, 247, 0.15)",
  color: "#c084fc",
  border: "1px solid rgba(168, 85, 247, 0.35)",
  "white-space": "nowrap",
} as const;

/** Badges in a list (each with its explanation as a tooltip). */
export function BadgeList(props: { labels: BadgeLabel[] }) {
  const { t } = useI18n();
  return (
    <Show when={props.labels.length > 0}>
      <ul
        aria-label={t("Karaoke")}
        style={{
          display: "inline-flex",
          gap: "6px",
          "flex-wrap": "wrap",
          margin: 0,
          padding: 0,
          "list-style": "none",
        }}
      >
        <For each={props.labels}>
          {(label) => (
            <li title={label.title} style={badge}>
              {label.text}
            </li>
          )}
        </For>
      </ul>
    </Show>
  );
}

/** The marks as badges: what a video can do for karaoke before it is played. */
export function KaraokeBadges(props: { marks?: SongMarks }) {
  const { t } = useI18n();
  const labels = () => {
    const m = props.marks;
    if (!m) return [];
    const out: BadgeLabel[] = [];
    if (m.karaokeFile)
      out.push(
        ...(m.notes
          ? notesLabels(t, m.notes)
          : [{ text: t("Karaoke file"), title: t("Notes to sing for points") }]),
      );
    else if (m.usdbFile)
      out.push({ text: t("USDB has a file"), title: t("USDB has a karaoke file for this video") });
    if (m.syncedLyrics)
      out.push({ text: t("Synced lyrics"), title: t("Lyrics that follow the song") });
    else if (m.lyrics) out.push({ text: t("Lyrics"), title: t("Lyrics") });
    if (m.voiceSeparated)
      out.push({ text: t("Backing track"), title: t("The voice is separated from the music") });
    if (m.bestScore != null)
      out.push({ text: t(`Best score ${m.bestScore}`), title: t("Sung here before") });
    return out;
  };
  return <BadgeList labels={labels()} />;
}
