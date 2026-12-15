import type { Accessor } from "solid-js";

/**
 * Night mode's audio chain: a dialogue boost (~2 kHz, +6 dB) and a compressor that tames
 * loud scenes. The chain is made on first use, because a browser allows a media element
 * only one audio source; until then the video plays through the default output.
 */
export function useNightAudio(opts: {
  video: () => HTMLMediaElement | undefined;
  nightMode: Accessor<boolean>;
  setNightMode: (on: boolean) => void;
  isCasting: Accessor<boolean>;
}) {
  let audioCtx: AudioContext | null = null;
  let audioSource: MediaElementAudioSourceNode | null = null;
  let dialogueBoostFilter: BiquadFilterNode | null = null;
  let compressorNode: DynamicsCompressorNode | null = null;

  const connect = () => {
    if (!audioCtx || !audioSource) return;
    audioSource.disconnect();
    if (dialogueBoostFilter) dialogueBoostFilter.disconnect();
    if (compressorNode) compressorNode.disconnect();
    const output = audioCtx.destination;

    if (opts.nightMode() && dialogueBoostFilter && compressorNode) {
      audioSource.connect(dialogueBoostFilter);
      dialogueBoostFilter.connect(compressorNode);
      compressorNode.connect(output);
    } else {
      audioSource.connect(output);
    }
  };

  const init = () => {
    const video = opts.video();
    if (!video || audioCtx) return;
    try {
      const AudioCtxClass =
        window.AudioContext ||
        (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!AudioCtxClass) return;
      audioCtx = new AudioCtxClass();

      // Center vocal boost peaking filter (~2 kHz, +6 dB)
      dialogueBoostFilter = audioCtx.createBiquadFilter();
      dialogueBoostFilter.type = "peaking";
      dialogueBoostFilter.frequency.value = 2000;
      dialogueBoostFilter.Q.value = 1.4;
      dialogueBoostFilter.gain.value = 6;

      // Dynamics compressor to tame sudden explosions and lift whisper dialogue
      compressorNode = audioCtx.createDynamicsCompressor();
      compressorNode.threshold.value = -24;
      compressorNode.knee.value = 30;
      compressorNode.ratio.value = 12;
      compressorNode.attack.value = 0.003;
      compressorNode.release.value = 0.25;

      audioSource = audioCtx.createMediaElementSource(video);
      connect();
    } catch {
      if (!audioSource) {
        void audioCtx?.close().catch(() => {});
        audioCtx = null;
      }
      // Browser WebAudio policy or already connected
    }
  };

  return {
    /** Whether the processing chain exists (night mode can be requested without it). */
    ready: () => audioCtx !== null,
    /** On play with night mode on: make the chain and wake a suspended context. */
    resume: () => {
      init();
      if (audioCtx?.state === "suspended") void audioCtx.resume().catch(() => {});
    },
    toggle: () => {
      if (opts.isCasting()) return;
      init();
      if (audioCtx && audioCtx.state === "suspended") {
        audioCtx.resume();
      }
      opts.setNightMode(!opts.nightMode());
      connect();
    },
    close: () => {
      if (audioCtx) {
        audioCtx.close().catch(() => {});
      }
    },
  };
}
