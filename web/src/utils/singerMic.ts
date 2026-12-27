import { inputLatency, type MicChoice, type OpenedMic, openMic, SINGING } from "./microphones";
import { detectPitch, hzToMidi } from "./pitch";

/**
 * One singer's microphone: what note is sung right now. It is listened to here only; nothing is
 * recorded, sent or played.
 */
export class SingerMic {
  /** From the note leaving the speakers to it being read here (ms). */
  latencyMs = 0;
  /** What was opened, once started. */
  opened: OpenedMic | null = null;
  /** The microphone was pulled out or taken away. */
  onEnded: () => void = () => {};
  private ctx: AudioContext | null = null;
  private analyser: AnalyserNode | null = null;
  private block = new Float32Array(0);
  /** Counts starts and stops, so a microphone allowed too late is let go of. */
  private turn = 0;

  /**
   * Opens the microphone; throws what the browser throws. False when `stop` or another `start` came first.
   * `remoteSound`: the music plays on another device, so the speakers here add nothing.
   */
  async start(choice: MicChoice, remoteSound: boolean): Promise<boolean> {
    this.stop();
    const turn = this.turn;
    let opened: OpenedMic;
    try {
      opened = await openMic(choice, SINGING);
    } catch (error) {
      if (turn !== this.turn) return false;
      throw error;
    }
    if (turn !== this.turn) {
      for (const track of opened.stream.getTracks()) track.stop();
      return false;
    }
    this.opened = opened;
    const ctx = new AudioContext();
    this.ctx = ctx;
    if (ctx.state === "suspended") void ctx.resume().catch(() => {});
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 2048;
    // The microphone goes to the analyser only, never to the speakers.
    const source = ctx.createMediaStreamSource(opened.stream);
    if (opened.used.side === "both") {
      source.connect(analyser);
    } else {
      const splitter = ctx.createChannelSplitter(2);
      source.connect(splitter);
      splitter.connect(analyser, opened.used.side === "left" ? 0 : 1);
    }
    this.analyser = analyser;
    this.block = new Float32Array(analyser.fftSize);
    // Out through the speakers, in through the mic, and half the analysed block.
    const speakers = remoteSound ? 0 : (ctx.outputLatency || 0) + (ctx.baseLatency || 0);
    this.latencyMs =
      1000 * (speakers + inputLatency(opened.stream)) + (500 * analyser.fftSize) / ctx.sampleRate;
    const track = opened.stream.getAudioTracks()[0];
    if (track) track.onended = () => this.onEnded();
    return true;
  }

  /** The note being sung, or null for silence and no clear pitch. */
  read(): { midi: number | null } {
    if (!this.ctx || !this.analyser) return { midi: null };
    this.analyser.getFloatTimeDomainData(this.block);
    const pitch = detectPitch(this.block, this.ctx.sampleRate);
    return { midi: pitch && pitch.clarity > 0.7 ? hzToMidi(pitch.hz) : null };
  }

  stop() {
    this.turn += 1;
    for (const track of this.opened?.stream.getTracks() ?? []) {
      track.onended = null;
      track.stop();
    }
    this.opened = null;
    this.analyser = null;
    void this.ctx?.close().catch(() => {});
    this.ctx = null;
  }
}
