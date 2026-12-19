import { createMemo, For, Show } from "solid-js";
import type { components } from "../../api/schema";
import { shownPitch, ULTRASTAR_C4 } from "../../utils/karaokeScore";

export type KaraokeSong = components["schemas"]["KaraokeSong"];
/** A pitch the singer sang: song time, MIDI note, and whether it hit the note. */
export interface SungPitch {
  ms: number;
  midi: number;
  hit: boolean;
}
type Line = components["schemas"]["KaraokeLine"];
type Note = components["schemas"]["KaraokeNote"];

/** The line on screen at `ms`: the one being sung, or the next one during a pause. */
export function lineAt(lines: readonly Line[], ms: number): Line | null {
  return lines.find((line) => line.endMs >= ms) ?? null;
}

export interface NoteBar {
  note: Note;
  /** Left edge and width as fractions of the line's length. */
  x: number;
  w: number;
  /** Top as a fraction of the lane's height (0 = highest pitch shown). */
  y: number;
  /** How much of the note has passed (0–1). */
  sung: number;
}

/** Shown pitch window: the line's own range, at least an octave, centred. */
export function pitchWindow(notes: readonly Note[]): [number, number] {
  const pitched = notes.filter((n) => n.kind === "normal" || n.kind === "golden");
  if (pitched.length === 0) return [-6, 6];
  const low = Math.min(...pitched.map((n) => n.pitch));
  const high = Math.max(...pitched.map((n) => n.pitch));
  const span = Math.max(12, high - low + 2);
  const mid = (low + high) / 2;
  return [mid - span / 2, mid + span / 2];
}

/** Where the singer's pitches during `line` are drawn: x and y fractions like the bars. */
export function layoutTrail(line: Line, trail: readonly SungPitch[]) {
  const length = Math.max(1, line.endMs - line.startMs);
  const [low, high] = pitchWindow(line.notes);
  const range = Math.max(1, high - low);
  const middle = (low + high) / 2 + ULTRASTAR_C4;
  return trail
    .filter((p) => p.ms >= line.startMs && p.ms <= line.endMs)
    .map((p) => {
      const note = line.notes.find((n) => p.ms >= n.startMs && p.ms < n.startMs + n.durationMs);
      const target = note ? note.pitch + ULTRASTAR_C4 : middle;
      const shown = shownPitch(p.midi, target) - ULTRASTAR_C4;
      return {
        x: (p.ms - line.startMs) / length,
        y: Math.max(0, Math.min(1, (high - shown) / range)),
        hit: p.hit,
      };
    });
}

/** Where each note of `line` is drawn at `ms`. */
export function layoutLine(line: Line, ms: number): NoteBar[] {
  const length = Math.max(1, line.endMs - line.startMs);
  const [low, high] = pitchWindow(line.notes);
  const range = Math.max(1, high - low);
  return line.notes.map((note) => {
    const pitched = note.kind === "normal" || note.kind === "golden";
    const y = pitched ? (high - note.pitch) / range : 0.5;
    const sung =
      note.durationMs > 0
        ? Math.max(0, Math.min(1, (ms - note.startMs) / note.durationMs))
        : ms >= note.startMs
          ? 1
          : 0;
    return {
      note,
      x: (note.startMs - line.startMs) / length,
      w: Math.max(0.004, note.durationMs / length),
      y: Math.max(0, Math.min(1, y)),
      sung,
    };
  });
}

const LANE = 120;
const BAR = 12;
const VOICE_COLOURS = ["var(--accent, #f5a524)", "#4cc9f0"];

/**
 * UltraStar pitch bars for the line being sung: higher notes higher up, the length of each
 * bar its duration, golden notes in gold, freestyle notes as outlines, and a playhead.
 * Sung parts of each bar fill with the singer's colour. Two lanes for a duet.
 */
export default function KaraokeNotes(props: {
  song: KaraokeSong;
  timeMs: number;
  /** The singer's pitches, drawn over the lane of `voice`. */
  trail?: readonly SungPitch[];
  voice?: number;
}) {
  return (
    <div class="mbl-karaoke-notes" aria-hidden="true">
      <For each={props.song.voices}>
        {(voice, index) => {
          const line = createMemo(() => lineAt(voice.lines, props.timeMs));
          const colour = () => VOICE_COLOURS[index() % VOICE_COLOURS.length];
          return (
            <Show when={line()}>
              {(current) => {
                const bars = () => layoutLine(current(), props.timeMs);
                const head = () =>
                  (props.timeMs - current().startMs) /
                  Math.max(1, current().endMs - current().startMs);
                return (
                  <div class="mbl-karaoke-lane">
                    <Show when={props.song.voices.length > 1 && voice.name}>
                      <small style={{ color: colour() }}>{voice.name}</small>
                    </Show>
                    <svg
                      viewBox={`0 0 1000 ${LANE + BAR}`}
                      preserveAspectRatio="none"
                      role="presentation"
                    >
                      <For each={bars()}>
                        {(bar) => {
                          const x = () => bar.x * 1000;
                          const w = () => bar.w * 1000;
                          const y = () => bar.y * LANE;
                          const golden = () =>
                            bar.note.kind === "golden" || bar.note.kind === "rapGolden";
                          const outline = () => bar.note.kind === "freestyle";
                          return (
                            <g data-kind={bar.note.kind}>
                              <rect
                                x={x()}
                                y={y()}
                                width={w()}
                                height={BAR}
                                rx={BAR / 2}
                                fill={outline() ? "none" : "rgba(255, 255, 255, 0.22)"}
                                stroke={
                                  golden()
                                    ? "#ffd166"
                                    : outline()
                                      ? "rgba(255, 255, 255, 0.5)"
                                      : "none"
                                }
                                stroke-width={2}
                                stroke-dasharray={outline() ? "6 4" : undefined}
                                vector-effect="non-scaling-stroke"
                              />
                              <Show when={bar.sung > 0 && !outline()}>
                                <rect
                                  x={x()}
                                  y={y()}
                                  width={w() * bar.sung}
                                  height={BAR}
                                  rx={BAR / 2}
                                  fill={golden() ? "#ffd166" : colour()}
                                />
                              </Show>
                            </g>
                          );
                        }}
                      </For>
                      <Show when={index() === (props.voice ?? 0) && props.trail}>
                        {(trail) => (
                          <For each={layoutTrail(current(), trail())}>
                            {(dot) => (
                              <rect
                                class="mbl-karaoke-sung"
                                data-hit={dot.hit ? "true" : undefined}
                                x={dot.x * 1000 - 3}
                                y={dot.y * LANE + BAR / 2 - 2}
                                width={6}
                                height={4}
                                rx={2}
                                fill={dot.hit ? "#3ddc84" : "rgba(255, 255, 255, 0.75)"}
                              />
                            )}
                          </For>
                        )}
                      </Show>
                      <Show when={head() >= 0 && head() <= 1}>
                        <line
                          x1={head() * 1000}
                          x2={head() * 1000}
                          y1={0}
                          y2={LANE + BAR}
                          stroke="rgba(255, 255, 255, 0.7)"
                          stroke-width={2}
                          vector-effect="non-scaling-stroke"
                        />
                      </Show>
                    </svg>
                  </div>
                );
              }}
            </Show>
          );
        }}
      </For>
    </div>
  );
}
