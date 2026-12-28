import type { components } from "../api/schema";

/**
 * The karaoke view on the TV: what the sender hands to MBL's Cast receiver. The receiver is one
 * page for every MBL server, and older receivers ignore the messages, so the ordinary text
 * track stays selected until a receiver that knows them has drawn the view.
 *
 * A message to a receiver holds at most 64 KB, so the song goes in numbered parts.
 */
export const KARAOKE_NAMESPACE = "urn:x-cast:com.mbl.karaoke";
const PART_CHARS = 12_000;
const MAX_PARTS = 60;
const MAX_LINES = 3000;
const MAX_NOTES = 12_000;
const MAX_TEXT = 400;

export type TvLyrics = Pick<components["schemas"]["LyricsResponse"], "lines" | "synced">;
export type TvNotes = Pick<components["schemas"]["KaraokeSong"], "voices">;
type LyricLine = TvLyrics["lines"][number];
type Voice = TvNotes["voices"][number];
type Note = Voice["lines"][number]["notes"][number];

export interface TvSong {
  lines: LyricLine[];
  voices: Voice[];
}

/** The address of a video without its token: the song is drawn over that one alone. */
export function mediaPath(contentId: string): string {
  try {
    return new URL(contentId).pathname;
  } catch {
    return "";
  }
}

/** The messages that show a song over the media at `contentId`. */
export function karaokeMessages(contentId: string, id: string, song: TvSong) {
  const data = JSON.stringify({
    lines: song.lines.map(({ startMs, text, words }) => ({ startMs, text, words })),
    voices: song.voices.map((v) => ({ name: v.name ?? undefined, lines: v.lines })),
  });
  const parts = Math.max(1, Math.ceil(data.length / PART_CHARS));
  if (parts > MAX_PARTS) return [];
  return Array.from({ length: parts }, (_, part) => ({
    type: "song" as const,
    schemaVersion: 1,
    id,
    media: mediaPath(contentId),
    part,
    parts,
    data: data.slice(part * PART_CHARS, (part + 1) * PART_CHARS),
  }));
}

const time = (value: unknown): number | null =>
  typeof value === "number" && Number.isFinite(value) && Math.abs(value) < 1e9 ? value : null;
const list = (value: unknown, max: number): unknown[] =>
  Array.isArray(value) ? value.slice(0, max) : [];
const words = (value: unknown): string =>
  typeof value === "string" ? value.slice(0, MAX_TEXT) : "";
const KINDS = ["normal", "golden", "freestyle", "rap", "rapGolden"];

/** The song in a message's data, with everything that is not one left out; null without lines. */
export function readSong(data: string): TvSong | null {
  let value: { lines?: unknown; voices?: unknown } | null;
  try {
    value = JSON.parse(data);
  } catch {
    return null;
  }
  const lines = list(value?.lines, MAX_LINES).flatMap((raw): LyricLine[] => {
    const line = raw as { startMs?: unknown; text?: unknown; words?: unknown } | null;
    const startMs = time(line?.startMs);
    if (startMs === null) return [];
    const timed = list(line?.words, MAX_TEXT).flatMap((w) => {
      const word = w as { startMs?: unknown; text?: unknown } | null;
      const at = time(word?.startMs);
      return at === null ? [] : [{ startMs: at, text: words(word?.text) }];
    });
    return [{ startMs, text: words(line?.text), words: timed }];
  });
  if (lines.length === 0) return null;
  let left = MAX_NOTES;
  const voices = list(value?.voices, 2).map((raw): Voice => {
    const voice = raw as { name?: unknown; lines?: unknown } | null;
    return {
      name: words(voice?.name).slice(0, 40) || null,
      lines: list(voice?.lines, MAX_LINES).flatMap((l) => {
        const line = l as { startMs?: unknown; endMs?: unknown; notes?: unknown } | null;
        const startMs = time(line?.startMs);
        const endMs = time(line?.endMs);
        if (startMs === null || endMs === null) return [];
        const notes = list(line?.notes, left).flatMap((n): Note[] => {
          const note = n as Partial<Record<keyof Note, unknown>> | null;
          const at = time(note?.startMs);
          const durationMs = time(note?.durationMs);
          const pitch = time(note?.pitch);
          if (at === null || durationMs === null || pitch === null) return [];
          if (!KINDS.includes(note?.kind as string)) return [];
          return [{ startMs: at, durationMs, pitch, kind: note?.kind as Note["kind"], text: "" }];
        });
        left -= notes.length;
        return [{ startMs, endMs, notes }];
      }),
    };
  });
  return { lines, voices: voices.filter((v) => v.lines.length > 0) };
}

/** Puts the parts of a song together; gives the song with its last part. */
export function karaokeInbox() {
  let id = "";
  let got: string[] = [];
  return (message: unknown): { media: string; song: TvSong } | null => {
    const m = message as Record<string, unknown> | null;
    if (m?.type !== "song" || m.schemaVersion !== 1) return null;
    const { part, parts, data, media } = m;
    if (typeof m.id !== "string" || typeof data !== "string" || typeof media !== "string")
      return null;
    if (!Number.isInteger(part) || !Number.isInteger(parts) || data.length > PART_CHARS)
      return null;
    const [at, count] = [part as number, parts as number];
    if (count < 1 || count > MAX_PARTS || at < 0 || at >= count) return null;
    if (m.id !== id || got.length !== count) {
      id = m.id;
      got = Array.from({ length: count }, () => "");
    }
    got[at] = data;
    if (got.some((text) => text === "")) return null;
    const song = readSong(got.join(""));
    id = "";
    got = [];
    return song && { media, song };
  };
}
