import { KARAOKE_NAMESPACE, karaokeInbox, mediaPath, type TvSong } from "./castKaraoke";
import type { ReceiverContext } from "./castReceiver";
import { layoutLine, lineAt } from "./karaokeLayout";
import {
  activeLine,
  activeWord,
  countdown,
  lineProgress,
  lineWords,
  wordProgress,
} from "./lyricsLines";

/** What the view needs of Google's player. */
export interface KaraokePlayer {
  getCurrentTimeSec: () => number;
  getPlayerState: () => string;
  getMediaInformation: () => { contentId?: string; contentUrl?: string } | null;
  getTextTracksManager?: () => {
    getActiveTracks: () => { trackId: number }[];
    setActiveByIds: (ids: number[]) => void;
  };
}

const COLOURS = ["#f5a524", "#4cc9f0"];
const GOLD = "#ffd166";
const FONT = "600 {}px system-ui, Roboto, sans-serif";
/** Time between pictures: normally, on a device that cannot keep up, and when nothing moves. */
const FAST_MS = 33;
const SLOW_MS = 66;
const IDLE_MS = 250;
/** A picture that takes this long on average makes the device a slow one. */
const HEAVY_MS = 14;

type Ctx = CanvasRenderingContext2D;

/** Text whose first part is filled with the singer's colour, centred on `x`. */
function sungText(
  c: Ctx,
  pieces: { text: string; done: number }[],
  x: number,
  y: number,
  size: number,
  max: number,
) {
  c.font = FONT.replace("{}", String(size));
  let widths = pieces.map((p) => c.measureText(p.text).width);
  const wide = widths.reduce((a, b) => a + b, 0);
  if (wide > max) {
    c.font = FONT.replace("{}", String(Math.floor((size * max) / wide)));
    widths = pieces.map((p) => c.measureText(p.text).width);
  }
  let left = x - widths.reduce((a, b) => a + b, 0) / 2;
  pieces.forEach(({ text, done }, i) => {
    c.fillStyle = "rgba(255,255,255,0.72)";
    c.fillText(text, left, y);
    if (done > 0) {
      c.save();
      c.beginPath();
      c.rect(left, y - size * 1.2, widths[i] * done, size * 1.8);
      c.clip();
      c.fillStyle = COLOURS[0];
      c.fillText(text, left, y);
      c.restore();
    }
    left += widths[i];
  });
}

/** Draws the song at `ms` over the lower part of the picture. */
export function drawKaraoke(c: Ctx, w: number, h: number, song: TvSong, ms: number) {
  c.clearRect(0, 0, w, h);
  const shade = c.createLinearGradient(0, 0, 0, h);
  shade.addColorStop(0, "rgba(6,8,12,0)");
  shade.addColorStop(0.18, "rgba(6,8,12,0.72)");
  shade.addColorStop(1, "rgba(6,8,12,0.92)");
  c.fillStyle = shade;
  c.fillRect(0, 0, w, h);
  c.textBaseline = "alphabetic";
  c.textAlign = "left";

  const edge = w * 0.06;
  const lanes = song.voices.length;
  const top = h * 0.14;
  const lane = lanes > 0 ? (h * 0.42) / lanes : 0;
  const bar = Math.max(6, h * 0.026);
  song.voices.forEach((voice, index) => {
    const line = lineAt(voice.lines, ms);
    if (!line) return;
    const y0 = top + index * lane;
    const height = lane - bar * 2;
    const wide = w - edge * 2;
    const colour = COLOURS[index % COLOURS.length];
    for (const { note, x, w: length, y, sung } of layoutLine(line, ms)) {
      const free = note.kind === "freestyle";
      const golden = note.kind === "golden" || note.kind === "rapGolden";
      const [bx, by, bw] = [edge + x * wide, y0 + y * height, length * wide];
      c.fillStyle = free
        ? "rgba(255,255,255,0.14)"
        : golden
          ? "rgba(255,209,102,0.42)"
          : "rgba(255,255,255,0.32)";
      c.fillRect(bx, by, Math.max(2, bw - 2), bar);
      if (sung > 0 && !free) {
        c.fillStyle = golden ? GOLD : colour;
        c.fillRect(bx, by, Math.max(2, bw - 2) * sung, bar);
      }
    }
    const head = (ms - line.startMs) / Math.max(1, line.endMs - line.startMs);
    if (head >= 0 && head <= 1) {
      c.fillStyle = "rgba(255,255,255,0.8)";
      c.fillRect(edge + head * wide - 1, y0, 2, height + bar);
    }
    if (lanes > 1 && voice.name) {
      c.font = FONT.replace("{}", String(Math.round(h * 0.05)));
      c.fillStyle = colour;
      c.fillText(voice.name, edge, y0 + h * 0.03);
    }
  });

  const size = Math.round(h * (lanes > 0 ? 0.125 : 0.16));
  const y = h * (lanes > 0 ? 0.75 : 0.55);
  const now = activeLine(song.lines, ms);
  const line = song.lines[now];
  const next = song.lines[now + 1];
  const max = w - edge * 2;
  if (line) {
    const timed = lineWords(line);
    const at = activeWord(timed, ms);
    const pieces =
      timed.length > 0
        ? timed.map((word, i) => ({
            text: word.text,
            done: i < at ? 1 : i > at ? 0 : wordProgress(timed, i, ms, next?.startMs),
          }))
        : [
            {
              text: line.text,
              done: lineProgress(line.text, line.startMs ?? 0, ms, next?.startMs),
            },
          ];
    sungText(c, pieces, w / 2, y, size, max);
  }
  if (next) sungText(c, [{ text: next.text, done: 0 }], w / 2, h * 0.92, size * 0.68, max);
  const dots = countdown(song.lines, now, ms);
  c.fillStyle = COLOURS[0];
  for (let i = 0; i < dots; i++) {
    c.beginPath();
    c.arc(w / 2 + (i - (dots - 1) / 2) * size, h * 0.09, size * 0.2, 0, Math.PI * 2);
    c.fill();
  }
}

/**
 * Draws the notes, the word being sung and the count-in over what the TV plays, in time with
 * the TV's own clock. The sender's text track is hidden while the view shows and comes back
 * after it; a song is only drawn over the media it was sent for.
 */
export function installKaraokeView(
  context: ReceiverContext,
  player: KaraokePlayer,
  doc: Document = document,
) {
  const inbox = karaokeInbox();
  let shown: { media: string; song: TvSong } | null = null;
  let canvas: HTMLCanvasElement | null = null;
  let hidden: number[] | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  // The player's clock moves in steps: it is carried on between them.
  let clock = { player: Number.NaN, at: 0 };
  let cost = 0;

  const tracks = (
    change: (manager: { active: () => number[]; set: (ids: number[]) => void }) => void,
  ) => {
    try {
      const manager = player.getTextTracksManager?.();
      if (manager)
        change({
          active: () => manager.getActiveTracks().map((t) => t.trackId),
          set: (ids) => manager.setActiveByIds(ids),
        });
    } catch {
      /* No media with text tracks right now. */
    }
  };
  const remove = () => {
    canvas?.remove();
    canvas = null;
  };
  const stop = () => {
    clearTimeout(timer);
    timer = undefined;
    shown = null;
    remove();
    if (hidden?.length) {
      const ids = hidden;
      tracks((t) => t.set(ids));
    }
    hidden = null;
  };
  const playing = (): string => {
    const media = player.getMediaInformation();
    return mediaPath(media?.contentUrl || media?.contentId || "") || (media?.contentId ?? "");
  };
  const now = (moving: boolean): number => {
    const seconds = player.getCurrentTimeSec();
    const at = performance.now();
    if (seconds !== clock.player || !moving) clock = { player: seconds, at };
    return seconds * 1000 + Math.min(1000, at - clock.at);
  };
  const tick = () => {
    if (!shown) return;
    const state = player.getPlayerState();
    const moving = state === "PLAYING";
    let wait = IDLE_MS;
    try {
      const over = playing();
      if (over && over !== shown.media) {
        // The next video has tracks of its own: the old choice is not put back on it.
        hidden = null;
        stop();
        return;
      }
      if (over && state !== "IDLE") {
        if (!canvas) {
          canvas = doc.createElement("canvas");
          canvas.width = 1280;
          canvas.height = 324;
          canvas.style.cssText =
            "position:fixed;left:0;right:0;bottom:0;width:100%;height:45%;z-index:5;pointer-events:none";
          doc.body.appendChild(canvas);
        }
        const c = canvas.getContext("2d");
        if (c) {
          tracks((t) => {
            const active = t.active();
            if (active.length === 0) return;
            hidden = active;
            t.set([]);
          });
          const before = performance.now();
          drawKaraoke(c, canvas.width, canvas.height, shown.song, now(moving));
          cost = cost * 0.9 + (performance.now() - before) * 0.1;
        }
        if (moving) wait = cost > HEAVY_MS ? SLOW_MS : FAST_MS;
      } else remove(); // Nothing plays: the last picture must not stay on the TV.
    } catch {
      // A view that cannot be drawn gives the text back.
      stop();
      return;
    }
    timer = setTimeout(tick, wait);
  };

  context.addCustomMessageListener(KARAOKE_NAMESPACE, ({ data }) => {
    let message = data;
    if (typeof data === "string") {
      try {
        message = JSON.parse(data);
      } catch {
        return;
      }
    }
    if ((message as { type?: unknown } | null)?.type === "clear") return stop();
    const song = inbox(message);
    if (!song) return;
    clearTimeout(timer);
    shown = song;
    tick();
  });
}
