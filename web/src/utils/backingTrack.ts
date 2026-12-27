import { type AudioGraph, onGraphClose } from "./audioGraph";

/**
 * A track played in the song's place: its backing (the song without its singer, separated on
 * the server), or either of them in another key. It plays in its own element that follows the
 * player's, and goes into the player's audio graph in place of the song, so the vocal cut, night
 * mode, the visualiser and the karaoke room's voices work as before:
 *
 *   song ─ silence → speakers   (still playing: its clock leads, at zero volume)
 *   backing ─ music → [vocal cut] → input → [night mode] → analyser → speakers
 */
interface Backing {
  el: HTMLAudioElement;
  node: MediaElementAudioSourceNode;
  url: string;
  stop: () => void;
}

const backings = new WeakMap<AudioGraph, Backing>();
const watched = new WeakSet<AudioGraph>();

/** Further apart than this, the backing jumps to the song; closer, it speeds up or slows down. */
export const SEEK_APART_S = 0.25;
export const NUDGE_APART_S = 0.03;

/** How the backing catches up with the song: a jump, or a playback rate for the next moment. */
export function followSong(
  backingS: number,
  songS: number,
  rate: number,
): { seek: boolean; rate: number } {
  const ahead = backingS - songS;
  if (Math.abs(ahead) > SEEK_APART_S) return { seek: true, rate };
  if (Math.abs(ahead) > NUDGE_APART_S)
    return { seek: false, rate: rate * (ahead > 0 ? 0.97 : 1.03) };
  return { seek: false, rate };
}

/** Plays `url` instead of the song through `graph`, or the song again with `null`. */
export function setBackingTrack(graph: AudioGraph, song: HTMLMediaElement, url: string | null) {
  const current = backings.get(graph);
  if (current && current.url === url) return;
  if (current) {
    current.stop();
    backings.delete(graph);
  }
  if (!url) return;
  const el = new Audio();
  el.preload = "auto";
  el.src = url;
  let node: MediaElementAudioSourceNode;
  try {
    node = graph.ctx.createMediaElementSource(el);
  } catch {
    return;
  }
  // Silenced, not cut off: an element whose audio goes nowhere stops its clock in Chrome, and
  // the backing would jump back to the same moment for ever.
  const silence = graph.ctx.createGain();
  silence.gain.value = 0;
  silence.connect(graph.ctx.destination);
  graph.source.disconnect();
  graph.source.connect(silence);
  node.connect(graph.music);
  const follow = () => {
    // A jump still under way: another one would start it over.
    if (el.seeking) return;
    if (song.paused || song.ended) {
      if (!el.paused) el.pause();
      if (Math.abs(el.currentTime - song.currentTime) > SEEK_APART_S)
        el.currentTime = song.currentTime;
      return;
    }
    const next = followSong(el.currentTime, song.currentTime, song.playbackRate);
    if (next.seek) el.currentTime = song.currentTime;
    if (el.playbackRate !== next.rate) el.playbackRate = next.rate;
    if (el.paused) void el.play().catch(() => {});
  };
  const events = ["play", "pause", "seeked", "ratechange", "ended"] as const;
  for (const name of events) song.addEventListener(name, follow);
  const timer = window.setInterval(follow, 250);
  el.addEventListener("loadedmetadata", follow, { once: true });
  const stop = () => {
    window.clearInterval(timer);
    for (const name of events) song.removeEventListener(name, follow);
    el.pause();
    el.removeAttribute("src");
    el.load();
    try {
      node.disconnect();
      graph.source.disconnect();
      silence.disconnect();
      graph.source.connect(graph.music);
    } catch {
      // The graph is closing.
    }
  };
  backings.set(graph, { el, node, url, stop });
  if (!watched.has(graph)) {
    watched.add(graph);
    onGraphClose(graph, () => {
      backings.get(graph)?.stop();
      backings.delete(graph);
    });
  }
  follow();
}

/** True while the graph plays a backing track. */
export function playsBackingTrack(graph: AudioGraph | null): boolean {
  return Boolean(graph && backings.has(graph));
}
