/**
 * One Web Audio graph per media element. A browser lets an element feed only one
 * `MediaElementAudioSourceNode`, so night mode and the music visualiser share it:
 *
 *   source → music → [vocal cut] → input → [night mode's filters] → analyser → speakers
 *
 * A track played in the song's place (its backing, or the song in another key) goes into `music`.
 *
 * The graph is made on first use only (from a click, so the context may start): once made,
 * the element's sound always goes through it, until the player closes.
 */
export interface AudioGraph {
  ctx: AudioContext;
  source: MediaElementAudioSourceNode;
  /** The song, or the track played in its place; the vocal cut works after it. */
  music: GainNode;
  /** Where the effects start (after the karaoke vocal cut); night mode connects from here. */
  input: GainNode;
  /** Where processing ends; it passes the sound on to the speakers. */
  analyser: AnalyserNode;
}

const graphs = new WeakMap<HTMLMediaElement, AudioGraph>();
const closers = new WeakMap<AudioGraph, (() => void)[]>();

/** Runs `fn` when the graph closes (the karaoke backing track stops its own element). */
export function onGraphClose(graph: AudioGraph, fn: () => void) {
  closers.set(graph, [...(closers.get(graph) ?? []), fn]);
}

/** The element's graph, made now if needed; null when Web Audio is missing or refused. */
export function audioGraph(el: HTMLMediaElement): AudioGraph | null {
  const known = graphs.get(el);
  if (known) return known;
  const Ctx =
    window.AudioContext ||
    (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctx) return null;
  let ctx: AudioContext | null = null;
  try {
    ctx = new Ctx();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 2048;
    analyser.smoothingTimeConstant = 0.75;
    analyser.connect(ctx.destination);
    const input = ctx.createGain();
    input.connect(analyser);
    const source = ctx.createMediaElementSource(el);
    const music = ctx.createGain();
    source.connect(music);
    music.connect(input);
    const graph = { ctx, source, music, input, analyser };
    graphs.set(el, graph);
    return graph;
  } catch {
    void ctx?.close().catch(() => {});
    return null;
  }
}

/** The element's graph if one was made, without making it. */
export function existingAudioGraph(el: HTMLMediaElement | undefined): AudioGraph | null {
  return el ? (graphs.get(el) ?? null) : null;
}

/** Wakes a context the browser started suspended (call from a click or `play`). */
export function wakeAudioGraph(graph: AudioGraph | null) {
  if (graph?.ctx.state === "suspended") void graph.ctx.resume().catch(() => {});
}

/** Closes the element's graph when the player goes away. */
export function closeAudioGraph(el: HTMLMediaElement | undefined) {
  const graph = existingAudioGraph(el);
  if (!el || !graph) return;
  graphs.delete(el);
  for (const fn of closers.get(graph) ?? []) fn();
  closers.delete(graph);
  void graph.ctx.close().catch(() => {});
}
