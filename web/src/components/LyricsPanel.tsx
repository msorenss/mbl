import { createEffect, createMemo, createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import type { KaraokeLevel } from "../utils/karaokeScore";
import KaraokeNotes, { type KaraokeSong } from "./player/KaraokeNotes";
import KaraokeRecord from "./player/KaraokeRecord";
import KaraokeSinger from "./player/KaraokeSinger";
import { Button } from "./ui";

type Lyrics = components["schemas"]["LyricsResponse"];
type Line = Lyrics["lines"][number];
export type LyricWord = components["schemas"]["LyricWord"];
export type LyricsViewMode = "inline" | "karaoke" | "off";

const VIEW_KEY = "mbl.lyricsView";
const DEFAULT_WORD_MS = 2500;

/** The viewer's last lyrics layout on this device ("inline" until one is chosen). */
export function lyricsViewMode(): LyricsViewMode {
  try {
    const stored = localStorage.getItem(VIEW_KEY);
    return stored === "karaoke" || stored === "off" ? stored : "inline";
  } catch {
    return "inline";
  }
}

export function setLyricsViewMode(mode: LyricsViewMode) {
  try {
    localStorage.setItem(VIEW_KEY, mode);
  } catch {
    // Private mode: the choice lasts for this player only.
  }
}

/** Index of the line being sung at `ms`, or -1 before the first timed line. */
export function activeLine(lines: Lyrics["lines"], ms: number): number {
  let active = -1;
  for (let i = 0; i < lines.length; i++) {
    const start = lines[i].startMs;
    if (start === undefined || start === null) continue;
    if (start <= ms) active = i;
    else break;
  }
  return active;
}

/** Enhanced LRC words for a line, if the server returned word timestamps. */
export function lineWords(line: Line): LyricWord[] {
  return Array.isArray(line.words) ? line.words : [];
}

/** Index of the word being sung at `ms`, or -1 before the first word stamp. */
export function activeWord(words: readonly LyricWord[], ms: number): number {
  let active = -1;
  for (let i = 0; i < words.length; i++) {
    if (words[i].startMs <= ms) active = i;
    else break;
  }
  return active;
}

/** Progress (0–1) through `words[index]` at `ms`, using the next word or line start as its end. */
export function wordProgress(
  words: readonly LyricWord[],
  index: number,
  ms: number,
  nextLineStartMs?: number | null,
): number {
  const word = words[index];
  if (!word) return 0;
  if (ms < word.startMs) return 0;
  const nextStart =
    words[index + 1]?.startMs ??
    (nextLineStartMs !== undefined && nextLineStartMs !== null && nextLineStartMs > word.startMs
      ? nextLineStartMs
      : word.startMs + DEFAULT_WORD_MS);
  const span = nextStart - word.startMs;
  if (span <= 0) return 1;
  return Math.max(0, Math.min(1, (ms - word.startMs) / span));
}

/** About how long a line without word times is sung: by its length, never past the next line. */
export function sungLengthMs(text: string, startMs: number, nextStartMs?: number | null): number {
  const guess = Math.max(1500, text.trim().length * 180);
  const gap =
    nextStartMs !== undefined && nextStartMs !== null && nextStartMs > startMs
      ? nextStartMs - startMs
      : guess;
  return Math.min(gap, guess);
}

/** Progress (0–1) through a line without word times, over its estimated sung length. */
export function lineProgress(
  text: string,
  startMs: number,
  ms: number,
  nextStartMs?: number | null,
): number {
  if (ms <= startMs) return 0;
  return Math.min(1, (ms - startMs) / sungLengthMs(text, startMs, nextStartMs));
}

/** When the line at `index` is likely sung to the end. */
function lineEndMs(line: Line, nextStartMs?: number | null): number | null {
  const start = line.startMs;
  if (start === undefined || start === null) return null;
  const words = lineWords(line);
  if (words.length > 0) return words[words.length - 1].startMs + 800;
  return start + sungLengthMs(line.text, start, nextStartMs);
}

const COUNTDOWN_MS = 3000;
const PAUSE_MS = 4000;

/**
 * Dots left (3, 2, 1) before the next line when it follows the intro or a pause of 4 s or
 * more, so the singer knows when to come in; 0 otherwise.
 */
export function countdown(lines: Lyrics["lines"], current: number, ms: number): number {
  const next = lines[current + 1];
  const nextStart = next?.startMs;
  if (nextStart === undefined || nextStart === null) return 0;
  const left = nextStart - ms;
  if (left <= 0 || left > COUNTDOWN_MS) return 0;
  const end = current < 0 ? 0 : lineEndMs(lines[current], nextStart);
  if (end === null || nextStart - end < PAUSE_MS) return 0;
  return Math.ceil(left / 1000);
}

function fill(pct: number) {
  return {
    background: `linear-gradient(90deg, var(--accent, #f5a524) ${pct}%, rgba(255, 255, 255, 0.58) ${pct}%)`,
    "-webkit-background-clip": "text",
    "background-clip": "text",
    color: "transparent",
    "white-space": "pre-wrap",
  } as const;
}

function WordText(props: {
  line: Line;
  active: boolean;
  timeMs: number;
  nextLineStartMs?: number | null;
}) {
  const words = () => lineWords(props.line);
  const hasWords = () => props.active && words().length > 0;
  const currentWord = () => activeWord(words(), props.timeMs);

  // Without word times the whole line fills over its estimated sung length.
  const linePct = () => {
    const start = props.line.startMs;
    if (start === undefined || start === null) return 0;
    return Math.round(
      lineProgress(props.line.text, start, props.timeMs, props.nextLineStartMs) * 100,
    );
  };
  return (
    <Show
      when={hasWords()}
      fallback={
        <Show when={props.active && props.line.startMs != null} fallback={props.line.text}>
          <span data-line-fill={linePct()} style={fill(linePct())}>
            {props.line.text}
          </span>
        </Show>
      }
    >
      <For each={words()}>
        {(word, i) => {
          const pct = () => {
            const cur = currentWord();
            if (i() < cur) return 100;
            if (i() > cur) return 0;
            return Math.round(
              wordProgress(words(), i(), props.timeMs, props.nextLineStartMs) * 100,
            );
          };
          return (
            <span data-word-active={i() === currentWord() ? "true" : undefined} style={fill(pct())}>
              {word.text}
            </span>
          );
        }}
      </For>
    </Show>
  );
}

/** Lyrics of a music track; synced lyrics follow playback, support word timings and click-to-seek. */
export default function LyricsPanel(props: {
  itemId: number;
  timeMs: number;
  mode?: LyricsViewMode;
  onSeek?: (seconds: number) => void;
  onAvailability?: (available: boolean) => void;
  onExitKaraoke?: () => void;
  /** Exact song position in ms (the media element's clock), for karaoke scoring. */
  clock?: () => number;
  playing?: boolean;
  /** For a karaoke room member: the music plays elsewhere; scores go to the room. */
  remoteSound?: boolean;
  /** Semitones the music plays above the song's own key (KaraokeSinger). */
  keyShift?: number;
  /** The element the music plays in here, so a recording can have it too. */
  music?: () => HTMLMediaElement | undefined;
  onSinging?: (singing: boolean, voice: number, level: KaraokeLevel) => void;
  onScore?: (score: number) => void;
  /** For a karaoke guest without an account: read the room's song with this token. */
  guestToken?: string;
  /** The track has a melody from its separated vocals (karaoke K6). */
  melody?: boolean;
  /** Bumped when the track's lyrics changed on the server (timing, a new file): fetch again. */
  revision?: number;
  /** The track's lyrics shift as the server applied it, and whether MBL found it itself. */
  onOffset?: (offsetMs: number, found: boolean) => void;
  /** The USDB song the words' file is from, when MBL keeps the file and an admin can reject it. */
  onUsdbFile?: (file: number | null) => void;
  /** Whether the notes are made by MBL, or were and an admin rejected them. */
  onMadeFile?: (state: "made" | "rejected" | null) => void;
  /** Fetch the notes in the other layouts too: singers at this device score with them. */
  wantNotes?: boolean;
  /** Told when the song's notes are fetched, or null when it has none. */
  onNotes?: (song: KaraokeSong | null) => void;
  /** MBL is lining a karaoke version up with the original: fetch again in a while. */
  onPending?: () => void;
  /** A song played from a site (`youtube:<id>`, karaoke K7): read its lyrics instead of the item's. */
  songKey?: string;
}) {
  const mode = () => props.mode ?? "inline";
  /** The singer's points so far, kept with a recording. */
  const [score, setScore] = createSignal(0);
  /** What the lyrics belong to: the site song's key, else the item id. */
  const subject = () => props.songKey ?? String(props.itemId);
  const [lyrics] = createResource(
    () => `${subject()}|${props.revision ?? 0}`,
    async (key) => {
      const target = key.slice(0, key.lastIndexOf("|"));
      const guest = props.guestToken;
      const result = guest
        ? await client.GET("/api/v1/karaoke/guest/lyrics", {
            params: { header: { "x-mbl-karaoke-guest": guest } },
          })
        : props.songKey
          ? await client.GET("/api/v1/online/songs/{key}/lyrics", {
              params: { path: { key: target } },
            })
          : await client.GET("/api/v1/items/{id}/lyrics", {
              params: { path: { id: Number(target) } },
            });
      const data = result.data;
      return data && Array.isArray(data.lines) && data.lines.length > 0 ? data : null;
    },
  );
  createEffect(() => {
    const data = lyrics();
    props.onAvailability?.(Boolean(data && data.lines.length > 0));
    props.onOffset?.(data?.offsetMs ?? 0, data?.offsetAuto === true);
    props.onUsdbFile?.(data?.usdbFile ?? null);
    if (data?.timingPending) props.onPending?.();
  });
  // Notes (pitch bars), fetched in the karaoke view when the lyrics have times: asking is also
  // what makes MBL prepare a file of its own, when that is on. Elsewhere only when there are
  // notes for sure, so other tracks cost no extra request.
  const notesKey = createMemo(() =>
    (mode() === "karaoke" || props.wantNotes) &&
    (lyrics()?.source === "ultraStar" ||
      props.melody ||
      props.remoteSound ||
      (mode() === "karaoke" && lyrics()?.synced))
      ? `${subject()}|${props.melody ? 1 : 0}|${props.revision ?? 0}`
      : null,
  );
  const [fetched] = createResource(notesKey, async (key): Promise<KaraokeSong | null> => {
    const target = key.split("|")[0];
    const guest = props.guestToken;
    const result = guest
      ? await client.GET("/api/v1/karaoke/guest/song", {
          params: { header: { "x-mbl-karaoke-guest": guest } },
        })
      : props.songKey
        ? await client.GET("/api/v1/online/songs/{key}/karaoke", {
            params: { path: { key: target } },
          })
        : await client.GET("/api/v1/items/{id}/karaoke", {
            params: { path: { id: Number(target) } },
          });
    return result.data ?? null;
  });
  // The resource keeps its last answer when nothing is asked for: that would be another song's.
  const song = () => (notesKey() ? fetched() : undefined);
  createEffect(() =>
    props.onNotes?.(fetched.loading || song()?.noPoints ? null : (song() ?? null)),
  );
  createEffect(() =>
    props.onMadeFile?.(
      song()?.madeWithAi || lyrics()?.madeWithAi
        ? "made"
        : lyrics()?.madeRejected
          ? "rejected"
          : null,
    ),
  );
  const current = createMemo(() => {
    const data = lyrics();
    return data?.synced ? activeLine(data.lines, props.timeMs) : -1;
  });
  const dots = createMemo(() => {
    const data = lyrics();
    return data?.synced ? countdown(data.lines, current(), props.timeMs) : 0;
  });
  const calm =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let list: HTMLOListElement | undefined;
  createEffect(() => {
    const index = current();
    if (mode() !== "inline" || index < 0 || !list) return;
    const line = list.children[index] as HTMLElement | undefined;
    line?.scrollIntoView?.({ block: "center", behavior: calm ? "auto" : "smooth" });
  });

  const seekLine = (line: Line) => {
    const start = line.startMs;
    if (start === undefined || start === null || !props.onSeek) return;
    props.onSeek(start / 1000);
  };

  const renderLineContent = (line: Line, index: number, big: boolean) => {
    const isActive = () => index === current();
    const nextLineStart = () => lyrics()?.lines[index + 1]?.startMs;
    const canSeek = () =>
      Boolean(props.onSeek && line.startMs !== undefined && line.startMs !== null);
    const content = (
      <WordText
        line={line}
        active={isActive()}
        timeMs={props.timeMs}
        nextLineStartMs={nextLineStart()}
      />
    );
    if (!canSeek()) return content;
    return (
      <button
        type="button"
        onClick={() => seekLine(line)}
        style={{
          all: "unset",
          cursor: "pointer",
          color: "inherit",
          font: "inherit",
          display: "inline-block",
          "max-width": "100%",
          padding: big ? "4px 12px" : "2px 8px",
          "border-radius": "6px",
        }}
      >
        {content}
      </button>
    );
  };

  return (
    <Show when={mode() !== "off" && lyrics()}>
      {(data) => (
        <Show
          when={mode() === "karaoke" && data().synced}
          fallback={
            <section
              aria-label="Lyrics"
              data-lyrics-mode={mode()}
              style={{
                "pointer-events": "auto",
                "max-height": mode() === "karaoke" ? "65vh" : "var(--lyrics-height, 45vh)",
                width: mode() === "karaoke" ? "min(860px, 92vw)" : "min(560px, 90vw)",
                "overflow-y": "auto",
                "text-align": "center",
                "line-height": mode() === "karaoke" ? "1.6" : "1.7",
                "font-size": mode() === "karaoke" ? "clamp(22px, 3vw, 34px)" : "18px",
                padding: "8px 12px",
              }}
            >
              <Show when={mode() === "karaoke" && props.onExitKaraoke}>
                <div style={{ "margin-bottom": "16px" }}>
                  <Button variant="ghost" size="sm" onClick={() => props.onExitKaraoke?.()}>
                    Exit karaoke
                  </Button>
                </div>
              </Show>
              <ol ref={list} style={{ "list-style": "none", margin: 0, padding: 0 }}>
                <For each={data().lines}>
                  {(line, index) => (
                    <li
                      aria-current={index() === current() ? "true" : undefined}
                      style={{
                        opacity: !data().synced || index() === current() ? 1 : 0.55,
                        "font-weight": index() === current() ? 700 : 400,
                        transition: calm ? undefined : "opacity 0.2s",
                        "min-height": "1.7em",
                      }}
                    >
                      {renderLineContent(line, index(), mode() === "karaoke")}
                    </li>
                  )}
                </For>
              </ol>
            </section>
          }
        >
          <section aria-label="Lyrics" data-lyrics-mode="karaoke" class="mbl-karaoke-view">
            {/* Outside the per-line parts, so singing and the score survive line changes. */}
            <Show when={song()}>
              {(notes) => (
                <Show
                  when={!notes().noPoints}
                  fallback={<KaraokeNotes song={notes()} timeMs={props.timeMs} />}
                >
                  <KaraokeSinger
                    song={notes()}
                    timeMs={props.timeMs}
                    clock={props.clock}
                    playing={props.playing}
                    remoteSound={props.remoteSound}
                    keyShift={props.keyShift}
                    subject={subject()}
                    onSinging={props.onSinging}
                    onScore={(points) => {
                      setScore(points);
                      props.onScore?.(points);
                    }}
                  />
                </Show>
              )}
            </Show>
            <Show when={current() > 0}>
              <div class="mbl-karaoke-line mbl-karaoke-past">
                {renderLineContent(data().lines[current() - 1], current() - 1, true)}
              </div>
            </Show>

            <Show
              when={current() >= 0}
              fallback={
                <div class="mbl-karaoke-intro" aria-hidden="true" data-countdown={dots()}>
                  {dots() > 0 ? "● ".repeat(dots()).trim() : "• • •"}
                </div>
              }
            >
              <div aria-current="true" class="mbl-karaoke-line mbl-karaoke-now">
                {renderLineContent(data().lines[current()], current(), true)}
              </div>
            </Show>

            <Show when={current() >= 0 && dots() > 0}>
              <div class="mbl-karaoke-countdown" aria-hidden="true" data-countdown={dots()}>
                {"● ".repeat(dots()).trim()}
              </div>
            </Show>
            <Show when={current() + 1 < data().lines.length}>
              <div class="mbl-karaoke-line mbl-karaoke-next">
                {renderLineContent(data().lines[current() + 1], current() + 1, true)}
              </div>
            </Show>

            <Show when={current() + 2 < data().lines.length}>
              <div class="mbl-karaoke-line mbl-karaoke-later">
                {renderLineContent(data().lines[current() + 2], current() + 2, true)}
              </div>
            </Show>

            {/* Guests have no account to keep a recording in. */}
            <Show when={props.clock && !props.guestToken}>
              <KaraokeRecord
                itemId={props.itemId}
                songKey={props.songKey}
                clock={() => props.clock?.() ?? props.timeMs}
                playing={props.playing}
                score={score()}
                music={props.music}
              />
            </Show>
            <Show when={song()?.madeWithAi}>
              <small data-testid="made-with-ai" style={{ color: "var(--text-secondary)" }}>
                {song()?.noPoints
                  ? "Made with AI"
                  : "Notes made with AI: they can be wrong, and the points are no high score."}
              </small>
            </Show>
            <Show when={props.onExitKaraoke}>
              <div class="mbl-karaoke-exit">
                <Button variant="ghost" size="sm" onClick={() => props.onExitKaraoke?.()}>
                  Exit karaoke
                </Button>
              </div>
            </Show>
          </section>
        </Show>
      )}
    </Show>
  );
}
