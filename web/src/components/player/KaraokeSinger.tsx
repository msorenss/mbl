import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  Show,
  untrack,
} from "solid-js";
import { KaraokeScorer, rating } from "../../utils/karaokeScore";
import { measureMicDelay } from "../../utils/micDelay";
import { detectPitch, hzToMidi } from "../../utils/pitch";
import { Button } from "../ui";
import KaraokeNotes, { type KaraokeSong, type SungPitch } from "./KaraokeNotes";

const DELAY_KEY = "mbl.karaoke.delay";
/** Pitch samples kept for drawing the singer's line. */
const TRAIL_MS = 12_000;

/** Extra delay the singer set for this device (ms), added to the measured one. */
export function storedDelay(): number {
  try {
    const value = Number(localStorage.getItem(DELAY_KEY));
    return Number.isFinite(value) ? Math.max(-500, Math.min(1000, value)) : 0;
  } catch {
    return 0;
  }
}

function storeDelay(ms: number) {
  try {
    localStorage.setItem(DELAY_KEY, String(ms));
  } catch {
    // Private mode: the delay lasts for this song only.
  }
}

/** Why the microphone could not be used, in words for the singer. */
export function micProblem(error: unknown, secure: boolean): string {
  if (!secure) return "The microphone needs a secure page (HTTPS or this computer).";
  const name = error instanceof DOMException ? error.name : "";
  if (name === "NotAllowedError" || name === "SecurityError")
    return "The microphone was not allowed. Allow it for this site and try again.";
  if (name === "NotFoundError") return "No microphone was found.";
  return "The microphone could not be started.";
}

/**
 * Karaoke with a score for one singer on this device: the pitch bars, the singer's own pitch
 * drawn over them, and points from 0 to 10 000. The microphone is listened to here only;
 * nothing is recorded or sent (KaraokeRecord does that, on a press). Song time comes from the player (`clock`), minus the time the
 * sound takes out through the speakers and back in through the microphone.
 */
export default function KaraokeSinger(props: {
  song: KaraokeSong;
  timeMs: number;
  clock?: () => number;
  playing?: boolean;
  /** The music plays on another device (a karaoke room): no speaker delay on this one. */
  remoteSound?: boolean;
  /** Told when singing starts or stops (with the part) and as the score grows. */
  onSinging?: (singing: boolean, voice: number) => void;
  onScore?: (score: number) => void;
  /** What `song` belongs to: points start over when it changes. */
  subject?: string;
}) {
  const [voiceIndex, setVoiceIndex] = createSignal(0);
  const voice = () => props.song.voices[voiceIndex()] ?? props.song.voices[0];
  const [singing, setSinging] = createSignal(false);
  const [problem, setProblem] = createSignal<string | null>(null);
  const [score, setScore] = createSignal(0);
  const [trail, setTrail] = createSignal<SungPitch[]>([]);
  const [delay, setDelay] = createSignal(storedDelay());
  const [measuring, setMeasuring] = createSignal(false);
  const [measured, setMeasured] = createSignal("");
  let scorer = new KaraokeScorer(voice());

  const lastEnd = createMemo(() =>
    Math.max(0, ...props.song.voices.flatMap((v) => v.lines.map((l) => l.endMs))),
  );
  const finished = () => singing() && props.timeMs > lastEnd() + 500;

  let stream: MediaStream | null = null;
  let ctx: AudioContext | null = null;
  let frame = 0;
  let measuredMs = 0;
  let lastSample = 0;

  const stop = () => {
    cancelAnimationFrame(frame);
    for (const track of stream?.getTracks() ?? []) track.stop();
    stream = null;
    void ctx?.close().catch(() => {});
    ctx = null;
    if (singing()) props.onSinging?.(false, voiceIndex());
    setSinging(false);
  };
  onCleanup(stop);

  const start = async () => {
    setProblem(null);
    const secure = window.isSecureContext;
    if (!secure || !navigator.mediaDevices?.getUserMedia) {
      setProblem(micProblem(null, secure));
      return;
    }
    try {
      // Echo cancellation keeps the music out of the mic; the others would bend the pitch.
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: false, autoGainControl: false },
      });
    } catch (error) {
      setProblem(micProblem(error, true));
      return;
    }
    ctx = new AudioContext();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 2048;
    // The microphone goes to the analyser only, never to the speakers.
    ctx.createMediaStreamSource(stream).connect(analyser);
    const block = new Float32Array(analyser.fftSize);
    // Chrome reports the input latency; the standard settings type does not have it yet.
    const settings = stream.getAudioTracks()[0]?.getSettings() as
      | (MediaTrackSettings & { latency?: number })
      | undefined;
    const trackLatency = Number(settings?.latency ?? 0);
    // Out through the speakers, in through the mic, and half the analysed block.
    const speakers = props.remoteSound ? 0 : (ctx.outputLatency || 0) + (ctx.baseLatency || 0);
    measuredMs =
      1000 * (speakers + (trackLatency || 0)) + (500 * analyser.fftSize) / ctx.sampleRate;
    scorer = new KaraokeScorer(voice());
    setScore(0);
    setTrail([]);
    setSinging(true);
    props.onSinging?.(true, voiceIndex());
    lastSample = 0;
    let reported = -1;
    let reportedAt = 0;
    const tick = () => {
      frame = requestAnimationFrame(tick);
      if (!ctx || !props.playing) return;
      analyser.getFloatTimeDomainData(block);
      const now = (props.clock?.() ?? props.timeMs) - measuredMs - delay();
      const span = lastSample > 0 ? Math.min(100, Math.max(0, now - lastSample)) : 0;
      lastSample = now;
      const pitch = detectPitch(block, ctx.sampleRate);
      const midi = pitch && pitch.clarity > 0.7 ? hzToMidi(pitch.hz) : null;
      const hit = span > 0 && scorer.add(now, midi, span);
      if (midi !== null)
        setTrail((t) => [...t.filter((p) => p.ms > now - TRAIL_MS), { ms: now, midi, hit }]);
      const points = scorer.score();
      setScore(points);
      // The room hears about it twice a second at most.
      if (points !== reported && performance.now() - reportedAt > 500) {
        reported = points;
        reportedAt = performance.now();
        props.onScore?.(points);
      }
    };
    frame = requestAnimationFrame(tick);
  };

  const measure = async () => {
    setProblem(null);
    setMeasured("");
    const secure = window.isSecureContext;
    if (!secure || !navigator.mediaDevices?.getUserMedia) {
      setProblem(micProblem(null, secure));
      return;
    }
    setMeasuring(true);
    try {
      const ms = await measureMicDelay();
      if (ms === null) {
        setProblem(
          "The clicks were not heard. Pause the song, turn the sound up and hold the microphone near the speakers.",
        );
        return;
      }
      setDelay(ms);
      storeDelay(ms);
      setMeasured("The mic delay is measured and saved on this device.");
    } catch (error) {
      setProblem(micProblem(error, true));
    } finally {
      setMeasuring(false);
    }
  };

  const startOver = () => {
    scorer = new KaraokeScorer(voice());
    setScore(0);
    setTrail([]);
  };
  const chooseVoice = (index: number) => {
    setVoiceIndex(index);
    if (singing()) props.onSinging?.(true, index);
    startOver();
  };
  // In a room the next song comes into the same view, with the microphone still on. New notes
  // for the same song (its timing was changed) keep the points.
  let scored = untrack(() => props.subject);
  createEffect(
    on(
      () => props.song,
      () => {
        if (props.subject === scored) return;
        scored = props.subject;
        startOver();
        props.onScore?.(0);
      },
      { defer: true },
    ),
  );

  return (
    <div class="mbl-karaoke-singer">
      <KaraokeNotes song={props.song} timeMs={props.timeMs} trail={trail()} voice={voiceIndex()} />
      <div class="mbl-karaoke-singer-bar">
        <Show
          when={singing()}
          fallback={
            <Button variant="primary" size="sm" data-tv-action="" onClick={() => void start()}>
              🎤 Sing for points
            </Button>
          }
        >
          <strong class="mbl-karaoke-score" aria-live="off">
            {score().toLocaleString()}
          </strong>
          <Button variant="ghost" size="sm" data-tv-action="" onClick={stop}>
            Stop singing
          </Button>
        </Show>
        <Show when={props.song.voices.length > 1}>
          <label>
            <span class="sr-only">Part</span>
            <select
              value={voiceIndex()}
              onChange={(e) => chooseVoice(Number(e.currentTarget.value))}
            >
              <For each={props.song.voices}>
                {(v, i) => <option value={i()}>{v.name ?? `Singer ${i() + 1}`}</option>}
              </For>
            </select>
          </label>
        </Show>
        <label title="Move this if the points come early or late on this device">
          <span>Mic delay</span>
          <select
            value={delay()}
            onChange={(e) => {
              const ms = Number(e.currentTarget.value);
              setDelay(ms);
              storeDelay(ms);
            }}
          >
            <For
              each={Array.from(
                new Set([-200, -100, 0, 50, 100, 150, 200, 300, 400, 600, delay()]),
              ).sort((a, b) => a - b)}
            >
              {(ms) => <option value={ms}>{`${ms > 0 ? "+" : ""}${ms} ms`}</option>}
            </For>
          </select>
        </label>
        {/* In a room the music comes from the host's speakers, not from this device. */}
        <Show when={!props.remoteSound && !singing()}>
          <Button
            variant="ghost"
            size="sm"
            disabled={measuring()}
            title="MBL plays a few clicks through the speakers and listens for them. Nothing is recorded."
            onClick={() => void measure()}
          >
            {measuring() ? "Listening…" : "Measure"}
          </Button>
        </Show>
      </div>
      <Show when={measured()}>{(text) => <p role="status">{text()}</p>}</Show>
      <Show when={problem()}>{(text) => <p class="mbl-karaoke-problem">{text()}</p>}</Show>
      <Show when={finished()}>
        <div class="mbl-karaoke-result" role="status">
          <strong>{score().toLocaleString()}</strong>
          <span>{rating(score())}</span>
        </div>
      </Show>
    </div>
  );
}
