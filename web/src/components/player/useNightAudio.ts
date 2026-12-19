import type { Accessor } from "solid-js";
import {
  type AudioGraph,
  audioGraph,
  closeAudioGraph,
  wakeAudioGraph,
} from "../../utils/audioGraph";

/**
 * Night mode's audio chain: a dialogue boost (~2 kHz, +6 dB) and a compressor that tames
 * loud scenes, in the element's shared audio graph (`utils/audioGraph`, also used by the
 * music visualiser). The chain is made on first use; until then the video plays through the
 * default output.
 */
export function useNightAudio(opts: {
  video: () => HTMLMediaElement | undefined;
  nightMode: Accessor<boolean>;
  setNightMode: (on: boolean) => void;
  isCasting: Accessor<boolean>;
}) {
  let graph: AudioGraph | null = null;
  let dialogueBoostFilter: BiquadFilterNode | null = null;
  let compressorNode: DynamicsCompressorNode | null = null;

  const connect = () => {
    if (!graph) return;
    const { input: source, analyser } = graph;
    source.disconnect();
    dialogueBoostFilter?.disconnect();
    compressorNode?.disconnect();
    if (opts.nightMode() && dialogueBoostFilter && compressorNode) {
      source.connect(dialogueBoostFilter);
      dialogueBoostFilter.connect(compressorNode);
      compressorNode.connect(analyser);
    } else {
      source.connect(analyser);
    }
  };

  const init = () => {
    const video = opts.video();
    if (!video || graph) return;
    graph = audioGraph(video);
    if (!graph) return;
    const ctx = graph.ctx;
    // Center vocal boost peaking filter (~2 kHz, +6 dB)
    dialogueBoostFilter = ctx.createBiquadFilter();
    dialogueBoostFilter.type = "peaking";
    dialogueBoostFilter.frequency.value = 2000;
    dialogueBoostFilter.Q.value = 1.4;
    dialogueBoostFilter.gain.value = 6;
    // Dynamics compressor to tame sudden explosions and lift whisper dialogue
    compressorNode = ctx.createDynamicsCompressor();
    compressorNode.threshold.value = -24;
    compressorNode.knee.value = 30;
    compressorNode.ratio.value = 12;
    compressorNode.attack.value = 0.003;
    compressorNode.release.value = 0.25;
    connect();
  };

  return {
    /** Whether the processing chain exists (night mode can be requested without it). */
    ready: () => graph !== null,
    /** On play with night mode on: make the chain and wake a suspended context. */
    resume: () => {
      init();
      wakeAudioGraph(graph);
    },
    toggle: () => {
      if (opts.isCasting()) return;
      init();
      wakeAudioGraph(graph);
      opts.setNightMode(!opts.nightMode());
      connect();
    },
    close: () => {
      closeAudioGraph(opts.video());
      graph = null;
    },
  };
}
