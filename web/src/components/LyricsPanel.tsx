import { createEffect, createMemo, createResource, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button } from "./ui";

type Lyrics = components["schemas"]["LyricsResponse"];
type Line = Lyrics["lines"][number];
export type LyricWord = components["schemas"]["LyricWord"];
export type LyricsViewMode = "inline" | "karaoke";

const VIEW_KEY = "mbl.lyricsView";
const DEFAULT_WORD_MS = 2500;

/** The viewer's last lyrics layout on this device ("inline" until one is chosen). */
export function lyricsViewMode(): LyricsViewMode {
  try {
    return localStorage.getItem(VIEW_KEY) === "karaoke" ? "karaoke" : "inline";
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

function WordText(props: {
  line: Line;
  active: boolean;
  timeMs: number;
  nextLineStartMs?: number | null;
}) {
  const words = () => lineWords(props.line);
  const hasWords = () => props.active && words().length > 0;
  const currentWord = () => activeWord(words(), props.timeMs);

  return (
    <Show when={hasWords()} fallback={props.line.text}>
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
            <span
              data-word-active={i() === currentWord() ? "true" : undefined}
              style={{
                background: `linear-gradient(90deg, var(--accent, #f5a524) ${pct()}%, rgba(255, 255, 255, 0.58) ${pct()}%)`,
                "-webkit-background-clip": "text",
                "background-clip": "text",
                color: "transparent",
                "white-space": "pre-wrap",
              }}
            >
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
}) {
  const mode = () => props.mode ?? "inline";
  const [lyrics] = createResource(
    () => props.itemId,
    async (id) => {
      const result = await client.GET("/api/v1/items/{id}/lyrics", {
        params: { path: { id } },
      });
      const data = result.data;
      return data && Array.isArray(data.lines) && data.lines.length > 0 ? data : null;
    },
  );
  createEffect(() => {
    const data = lyrics();
    props.onAvailability?.(Boolean(data && data.lines.length > 0));
  });
  const current = createMemo(() => {
    const data = lyrics();
    return data?.synced ? activeLine(data.lines, props.timeMs) : -1;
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
    <Show when={lyrics()}>
      {(data) => (
        <Show
          when={mode() === "karaoke" && data().synced}
          fallback={
            <section
              aria-label="Lyrics"
              data-lyrics-mode={mode()}
              style={{
                "pointer-events": "auto",
                "max-height": mode() === "karaoke" ? "65vh" : "45vh",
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
          <section
            aria-label="Lyrics"
            data-lyrics-mode="karaoke"
            style={{
              "pointer-events": "auto",
              width: "min(960px, 92vw)",
              display: "flex",
              "flex-direction": "column",
              "align-items": "center",
              "justify-content": "center",
              gap: "20px",
              "text-align": "center",
              padding: "24px 16px 64px",
              "text-shadow": "0 2px 18px rgba(0, 0, 0, 0.85)",
            }}
          >
            <Show when={current() > 0}>
              <div
                style={{
                  "font-size": "clamp(18px, 2.4vw, 28px)",
                  opacity: 0.42,
                  "line-height": 1.35,
                  "max-width": "100%",
                }}
              >
                {renderLineContent(data().lines[current() - 1], current() - 1, true)}
              </div>
            </Show>

            <Show
              when={current() >= 0}
              fallback={
                <div
                  role="status"
                  aria-label="Intro"
                  style={{
                    "font-size": "clamp(32px, 5vw, 56px)",
                    "letter-spacing": "0.35em",
                    opacity: 0.8,
                    color: "var(--accent, #f5a524)",
                  }}
                >
                  • • •
                </div>
              }
            >
              <div
                aria-current="true"
                style={{
                  "font-size": "clamp(28px, 5vw, 56px)",
                  "font-weight": 800,
                  "line-height": 1.25,
                  "max-width": "100%",
                  color: "#fff",
                }}
              >
                {renderLineContent(data().lines[current()], current(), true)}
              </div>
            </Show>

            <Show when={current() + 1 < data().lines.length}>
              <div
                style={{
                  "font-size": "clamp(20px, 2.8vw, 32px)",
                  opacity: 0.62,
                  "font-weight": 500,
                  "line-height": 1.35,
                  "max-width": "100%",
                }}
              >
                {renderLineContent(data().lines[current() + 1], current() + 1, true)}
              </div>
            </Show>

            <Show when={current() + 2 < data().lines.length}>
              <div
                style={{
                  "font-size": "clamp(16px, 2vw, 24px)",
                  opacity: 0.34,
                  "line-height": 1.35,
                  "max-width": "100%",
                }}
              >
                {renderLineContent(data().lines[current() + 2], current() + 2, true)}
              </div>
            </Show>

            <Show when={props.onExitKaraoke}>
              <Button variant="ghost" size="sm" onClick={() => props.onExitKaraoke?.()}>
                Exit karaoke
              </Button>
            </Show>
          </section>
        </Show>
      )}
    </Show>
  );
}
