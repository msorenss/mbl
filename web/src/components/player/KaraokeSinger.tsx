import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
  untrack,
} from "solid-js";
import {
  type KaraokeLevel,
  KaraokeScorer,
  LEVEL_NAMES,
  rating,
  storedLevel,
  storeLevel,
} from "../../utils/karaokeScore";
import { measureMicDelay } from "../../utils/micDelay";
import {
  DEFAULT_MIC,
  listMicrophones,
  type MicChoice,
  micName,
  sameMic,
  storeDelay,
  storedDelay,
  storedMic,
  storeMic,
} from "../../utils/microphones";
import { SingerMic } from "../../utils/singerMic";
import { Button } from "../ui";
import KaraokeNotes, { type KaraokeSong, type SungPitch } from "./KaraokeNotes";

/** Pitch samples kept for drawing the singer's line. */
const TRAIL_MS = 12_000;

/** Why the microphone could not be used, in words for the singer. */
export function micProblem(error: unknown, secure: boolean): string {
  if (!secure) return "The microphone needs a secure page (HTTPS or this computer).";
  const name = error instanceof DOMException ? error.name : "";
  if (name === "NotAllowedError" || name === "SecurityError")
    return "The microphone was not allowed. Allow it for this site and try again.";
  if (name === "NotFoundError") return "No microphone was found.";
  return "The microphone could not be started.";
}

/** What a singer reads when their microphone is not there. */
export function notConnected(mic: MicChoice): string {
  return `${mic.label} is not connected. The default microphone is used.`;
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
  /** Told when singing starts or stops (with the part and the level) and as the score grows. */
  onSinging?: (singing: boolean, voice: number, level: KaraokeLevel) => void;
  onScore?: (score: number) => void;
  /** Semitones the music plays above the song's own key; the notes stay as written. */
  keyShift?: number;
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
  const [level, setLevel] = createSignal(storedLevel());
  const [choice, setChoice] = createSignal(storedMic());
  const [mics, setMics] = createSignal<MicChoice[]>([DEFAULT_MIC]);
  const refreshMics = async () => setMics(await listMicrophones());
  /** Its place in the list; the default when it is not connected. */
  const micIndex = () =>
    Math.max(
      0,
      mics().findIndex((m) => sameMic(m, choice())),
    );
  let scorer = new KaraokeScorer(voice(), level());

  const lastEnd = createMemo(() =>
    Math.max(0, ...props.song.voices.flatMap((v) => v.lines.map((l) => l.endMs))),
  );
  const finished = () => singing() && props.timeMs > lastEnd() + 500;

  const mic = new SingerMic();
  let frame = 0;
  let lastSample = 0;

  const release = () => {
    cancelAnimationFrame(frame);
    mic.stop();
  };
  const stop = () => {
    release();
    if (singing()) props.onSinging?.(false, voiceIndex(), level());
    setSinging(false);
  };
  onCleanup(stop);

  mic.onEnded = () => {
    stop();
    setProblem("The microphone was disconnected.");
  };

  /**
   * Opens the chosen microphone. False when that did not work (singing ends, and the singer is
   * told why) or when another was asked for meanwhile.
   */
  const listen = async (): Promise<boolean> => {
    setProblem(null);
    const secure = window.isSecureContext;
    if (!secure || !navigator.mediaDevices?.getUserMedia) {
      setProblem(micProblem(null, secure));
      return false;
    }
    const wanted = choice();
    try {
      if (!(await mic.start(wanted, props.remoteSound ?? false))) return false;
    } catch (error) {
      stop();
      setProblem(micProblem(error, true));
      return false;
    }
    if (mic.opened?.fellBack) setProblem(notConnected(wanted));
    setDelay(storedDelay(mic.opened?.used.deviceId));
    // The browser names the microphones now that one is allowed.
    void refreshMics();
    return true;
  };

  const start = async () => {
    if (!(await listen())) return;
    scorer = new KaraokeScorer(voice(), level());
    setScore(0);
    setTrail([]);
    setSinging(true);
    props.onSinging?.(true, voiceIndex(), level());
    lastSample = 0;
    let reported = -1;
    let reportedAt = 0;
    const tick = () => {
      frame = requestAnimationFrame(tick);
      if (!props.playing) return;
      const now = (props.clock?.() ?? props.timeMs) - mic.latencyMs - delay();
      const span = lastSample > 0 ? Math.min(100, Math.max(0, now - lastSample)) : 0;
      lastSample = now;
      const sung = mic.read().midi;
      const midi = sung === null ? null : sung - (props.keyShift ?? 0);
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
      const heard = await measureMicDelay(choice());
      if (heard === null) {
        setProblem(
          "The clicks were not heard. Pause the song, turn the sound up and hold the microphone near the speakers.",
        );
        return;
      }
      setDelay(heard.ms);
      storeDelay(heard.ms, heard.deviceId);
      void refreshMics();
      setMeasured("The mic delay is measured and saved on this device.");
    } catch (error) {
      setProblem(micProblem(error, true));
    } finally {
      setMeasuring(false);
    }
  };

  const startOver = () => {
    scorer = new KaraokeScorer(voice(), level());
    setScore(0);
    setTrail([]);
  };
  const chooseVoice = (index: number) => {
    setVoiceIndex(index);
    if (singing()) props.onSinging?.(true, index, level());
    startOver();
  };
  const chooseLevel = (next: KaraokeLevel) => {
    setLevel(next);
    storeLevel(next);
    if (singing()) props.onSinging?.(true, voiceIndex(), next);
    startOver();
  };
  /** Changes the microphone, also while singing: the points so far stay. */
  const chooseMic = (next: MicChoice) => {
    setChoice(next);
    storeMic(next);
    setDelay(storedDelay(next.deviceId));
    if (singing()) void listen();
  };
  onMount(() => {
    void refreshMics();
    const devices = navigator.mediaDevices;
    const changed = () => void refreshMics();
    devices?.addEventListener?.("devicechange", changed);
    onCleanup(() => devices?.removeEventListener?.("devicechange", changed));
  });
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
        <label title="How close to the right note you must be. Another level starts the points over.">
          <span>Level</span>
          <select
            name="level"
            data-tv-action=""
            value={level()}
            onChange={(e) => chooseLevel(e.currentTarget.value as KaraokeLevel)}
          >
            <For each={Object.keys(LEVEL_NAMES) as KaraokeLevel[]}>
              {(name) => <option value={name}>{LEVEL_NAMES[name]}</option>}
            </For>
          </select>
        </label>
        <Show when={mics().length > 1}>
          <label>
            <span>Microphone</span>
            <select
              name="microphone"
              data-tv-action=""
              onChange={(e) => chooseMic(mics()[Number(e.currentTarget.value)] ?? DEFAULT_MIC)}
            >
              <For each={mics()}>
                {(m, i) => (
                  <option value={i()} selected={i() === micIndex()}>
                    {micName(m)}
                  </option>
                )}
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
              storeDelay(ms, mic.opened?.used.deviceId ?? choice().deviceId);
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
