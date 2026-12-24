import { storedDelay } from "../components/player/KaraokeSinger";
import type { AudioGraph } from "./audioGraph";

/** What the server takes, the smallest files first; Safari only records the last one. */
const TYPES = ["audio/webm;codecs=opus", "audio/ogg;codecs=opus", "audio/mp4", "audio/webm"];
/** The server keeps half an hour. */
export const MAX_RECORDING_MS = 30 * 60 * 1000;

/** The sound type this browser records in, or null when it records none the server takes. */
export function recordingType(): string | null {
  if (typeof MediaRecorder === "undefined") return null;
  return TYPES.find((type) => MediaRecorder.isTypeSupported(type)) ?? null;
}

/**
 * How long the music is held back in a recording with music (s): the voice reaches it later,
 * by the time out through the speakers and in through the microphone, and by the delay the
 * singer set for this device.
 */
export function musicDelay(outputS: number, inputS: number, setMs: number): number {
  const delay = outputS + inputS + setMs / 1000;
  return Number.isFinite(delay) ? Math.min(1, Math.max(0, delay)) : 0;
}

export interface Recording {
  sound: Blob;
  durationMs: number;
}

/** One recording of the microphone, with the player's music mixed in when it is given. */
export class KaraokeRecorder {
  private readonly recorder: MediaRecorder;
  private readonly chunks: Blob[] = [];
  private readonly undo: () => void;
  private readonly done: Promise<void>;
  private soundMs = 0;
  private since: number | null = null;

  private constructor(stream: MediaStream, type: string, undo: () => void) {
    this.undo = undo;
    this.recorder = new MediaRecorder(stream, { mimeType: type, audioBitsPerSecond: 128_000 });
    this.recorder.ondataavailable = (e) => {
      if (e.data.size > 0) this.chunks.push(e.data);
    };
    this.done = new Promise((resolve) => {
      this.recorder.onstop = () => resolve();
    });
  }

  /** Asks for the microphone and starts; throws what the browser throws when it is refused. */
  static async start(type: string, music: AudioGraph | null): Promise<KaraokeRecorder> {
    const mic = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: false, autoGainControl: false },
    });
    const release = () => {
      for (const track of mic.getTracks()) track.stop();
    };
    try {
      let stream = mic;
      let undo = release;
      if (music) {
        const { ctx } = music;
        const mix = ctx.createMediaStreamDestination();
        const voice = ctx.createMediaStreamSource(mic);
        const settings = mic.getAudioTracks()[0]?.getSettings() as
          | (MediaTrackSettings & { latency?: number })
          | undefined;
        const later = ctx.createDelay(1);
        later.delayTime.value = musicDelay(
          (ctx.outputLatency || 0) + (ctx.baseLatency || 0),
          Number(settings?.latency ?? 0),
          storedDelay(),
        );
        voice.connect(mix);
        // Before the point where other singers' voices join, so only this one is recorded.
        music.input.connect(later);
        later.connect(mix);
        stream = mix.stream;
        undo = () => {
          release();
          voice.disconnect();
          later.disconnect();
          try {
            music.input.disconnect(later);
          } catch {
            // The player closed its graph first.
          }
        };
      }
      const made = new KaraokeRecorder(stream, type, undo);
      made.recorder.start(1000);
      made.since = performance.now();
      return made;
    } catch (error) {
      release();
      throw error;
    }
  }

  get lengthMs(): number {
    return this.soundMs + (this.since === null ? 0 : performance.now() - this.since);
  }

  /** Follows the song: a paused song leaves no silence in the recording. */
  setPlaying(playing: boolean) {
    if (this.recorder.state === "inactive" || playing === (this.since !== null)) return;
    if (playing) {
      this.recorder.resume();
      this.since = performance.now();
    } else {
      this.recorder.pause();
      this.soundMs = this.lengthMs;
      this.since = null;
    }
  }

  async stop(): Promise<Recording> {
    this.soundMs = this.lengthMs;
    this.since = null;
    if (this.recorder.state !== "inactive") this.recorder.stop();
    // A microphone that was unplugged has stopped the recorder already.
    await this.done;
    this.undo();
    const type = this.recorder.mimeType || this.chunks[0]?.type || "audio/webm";
    return {
      sound: new Blob(this.chunks, { type }),
      durationMs: Math.round(this.soundMs),
    };
  }
}
