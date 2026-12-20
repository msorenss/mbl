import type { AudioGraph } from "./audioGraph";

/**
 * How much of the singer is left in karaoke. "backing" plays the backing track HTDemucs
 * separated on the server (`utils/backingTrack`), when the track has one.
 */
export type VocalLevel = "normal" | "quieter" | "off" | "backing";

export const VOCAL_LEVELS: readonly VocalLevel[] = ["normal", "quieter", "off"];
export const VOCAL_LABELS: Record<VocalLevel, string> = {
  normal: "Vocals: normal",
  quieter: "Vocals: quieter",
  off: "Vocals: off",
  backing: "Vocals: backing track",
};

/** The levels a track offers: the backing track only once it has one. */
export function vocalLevels(backing: boolean): readonly VocalLevel[] {
  return backing ? [...VOCAL_LEVELS, "backing"] : VOCAL_LEVELS;
}

/** What plays: a stored "backing" falls back to the cut on tracks without a backing track. */
export function effectiveVocalLevel(level: VocalLevel, backing: boolean): VocalLevel {
  return level === "backing" && !backing ? "off" : level;
}

const KEY = "mbl.vocals";

export function storedVocalLevel(): VocalLevel {
  try {
    const value = localStorage.getItem(KEY);
    return value === "quieter" || value === "off" || value === "backing" ? value : "normal";
  } catch {
    return "normal";
  }
}

export function storeVocalLevel(level: VocalLevel) {
  try {
    localStorage.setItem(KEY, level);
  } catch {
    // Private mode: the choice lasts for this player only.
  }
}

export function nextVocalLevel(level: VocalLevel, levels = VOCAL_LEVELS): VocalLevel {
  return levels[(levels.indexOf(level) + 1) % levels.length];
}

/** How much of the centre's voice band is taken away (0 keeps the mix as it is). */
export function cutAmount(level: VocalLevel): number {
  return level === "off" ? 1 : level === "quieter" ? 0.6 : 0;
}

interface Cut {
  nodes: AudioNode[];
  amount: GainNode;
}
const cuts = new WeakMap<AudioGraph, Cut>();

/**
 * The karaoke "vocal cut": a lead voice is usually in the centre of a stereo mix, the same in
 * both channels. The centre ((L + R) / 2), band-passed to the voice (150 Hz–5 kHz), is taken
 * off both channels; the bass, the cymbals and everything panned to the sides stay. A mono
 * file loses its whole voice band, and vocals recorded wide stay; it is a quick trick, not
 * stem separation.
 *
 *   source ─┬─ splitter ─ L ───────────────────────────────┬─ merger L ─ input
 *           │            R ───────────────────────────────┼─ merger R
 *           │            L,R → ½ → highpass → lowpass → −amount ┘(both)
 */
export function setVocalCut(graph: AudioGraph, level: VocalLevel) {
  const amount = cutAmount(level);
  let cut = cuts.get(graph);
  if (amount === 0) {
    if (cut) {
      graph.source.disconnect();
      for (const node of cut.nodes) node.disconnect();
      cuts.delete(graph);
      graph.source.connect(graph.input);
    }
    return;
  }
  if (!cut) {
    const ctx = graph.ctx;
    const splitter = ctx.createChannelSplitter(2);
    const merger = ctx.createChannelMerger(2);
    const centre = ctx.createGain();
    centre.gain.value = 0.5;
    const highpass = ctx.createBiquadFilter();
    highpass.type = "highpass";
    highpass.frequency.value = 150;
    const lowpass = ctx.createBiquadFilter();
    lowpass.type = "lowpass";
    lowpass.frequency.value = 5000;
    const negative = ctx.createGain();
    graph.source.disconnect();
    graph.source.connect(splitter);
    splitter.connect(merger, 0, 0);
    splitter.connect(merger, 1, 1);
    splitter.connect(centre, 0);
    splitter.connect(centre, 1);
    centre.connect(highpass);
    highpass.connect(lowpass);
    lowpass.connect(negative);
    negative.connect(merger, 0, 0);
    negative.connect(merger, 0, 1);
    merger.connect(graph.input);
    cut = { nodes: [splitter, merger, centre, highpass, lowpass, negative], amount: negative };
    cuts.set(graph, cut);
  }
  cut.amount.gain.value = -amount;
}
