import { createEffect, createResource, createSignal, on, onCleanup, Show } from "solid-js";
import client from "../../api/client";
import { audioGraph, wakeAudioGraph } from "../../utils/audioGraph";
import {
  KaraokeRecorder,
  MAX_RECORDING_MS,
  type Recording,
  recordingType,
} from "../../utils/karaokeRecorder";
import { saveRecording } from "../../utils/karaokeRecordings";
import { clockText } from "../../utils/karaokeRoom";
import { Button } from "../ui";
import { micProblem } from "./KaraokeSinger";

type Taken = Recording & {
  itemId: number;
  songKey?: string;
  startMs: number;
  withMusic: boolean;
  key: number;
  score?: number;
};

/**
 * Records the singer when they ask for it, and only then: the voice, with the music when it
 * plays on this device. Stopping saves it under Karaoke → Recordings, where only they hear it.
 */
export default function KaraokeRecord(props: {
  itemId: number;
  songKey?: string;
  clock: () => number;
  playing?: boolean;
  score?: number;
  /** The player's element, when the music plays on this device. */
  music?: () => HTMLMediaElement | undefined;
  /** Semitones the music plays above the song's own key. */
  keyShift?: number;
}) {
  const type = recordingType();
  // Asked once: the administrator may have turned recordings off.
  const [allowed] = createResource(async () => {
    if (!type) return false;
    const res = await client
      .GET("/api/v1/karaoke/recordings", { params: { query: { scope: "mine" } } })
      .catch(() => undefined);
    return (res?.data?.maxBytes ?? 0) > 0;
  });
  const [recorder, setRecorder] = createSignal<KaraokeRecorder | null>(null);
  const [withMusic, setWithMusic] = createSignal(true);
  const [lengthMs, setLengthMs] = createSignal(0);
  const [status, setStatus] = createSignal<"idle" | "starting" | "saving" | "saved">("idle");
  const [problem, setProblem] = createSignal("");
  /** What could not be sent yet; it stays here until it is saved or dropped. */
  const [unsaved, setUnsaved] = createSignal<Taken | null>(null);
  let gone = false;
  // What was sung when recording began: it is saved under that song if the player moves on.
  let began: Pick<Taken, "itemId" | "songKey" | "startMs" | "withMusic" | "key"> | undefined;

  const save = async (taken: Taken) => {
    setStatus("saving");
    setProblem("");
    setUnsaved(taken);
    const refused = await saveRecording(taken);
    if (refused) {
      setStatus("idle");
      setProblem(refused);
      return;
    }
    setUnsaved(null);
    setStatus("saved");
  };

  const start = async () => {
    setProblem("");
    if (!window.isSecureContext || !navigator.mediaDevices?.getUserMedia || !type) {
      setProblem(micProblem(null, window.isSecureContext));
      return;
    }
    setStatus("starting");
    const element = withMusic() ? props.music?.() : undefined;
    const graph = element ? audioGraph(element) : null;
    wakeAudioGraph(graph);
    try {
      const made = await KaraokeRecorder.start(type, graph);
      if (gone) {
        // The player closed while the browser asked for the microphone.
        void made.stop();
        return;
      }
      began = {
        itemId: props.itemId,
        songKey: props.songKey,
        startMs: Math.max(0, Math.round(props.clock())),
        withMusic: graph !== null,
        key: props.keyShift ?? 0,
      };
      setLengthMs(0);
      setRecorder(made);
      setStatus("idle");
    } catch (error) {
      setStatus("idle");
      setProblem(micProblem(error, true));
    }
  };

  const stop = async () => {
    const made = recorder();
    if (!made || !began) return;
    const song = began;
    setRecorder(null);
    const score = props.score || undefined;
    const taken = await made.stop();
    if (taken.sound.size > 0 && taken.durationMs > 1000) await save({ ...taken, ...song, score });
  };

  createEffect(() => {
    recorder()?.setPlaying(props.playing !== false);
  });
  // In a room the next song comes into the same view: the recording ends with its own song.
  createEffect(
    on(
      () => `${props.songKey ?? ""}|${props.itemId}`,
      () => void stop(),
      { defer: true },
    ),
  );
  // The voice alone is played over the song in one key, so another key ends that recording.
  createEffect(
    on(
      () => props.keyShift ?? 0,
      () => {
        if (began && !began.withMusic) void stop();
      },
      { defer: true },
    ),
  );
  const timer = window.setInterval(() => {
    const made = recorder();
    if (!made) return;
    setLengthMs(made.lengthMs);
    if (made.lengthMs >= MAX_RECORDING_MS) void stop();
  }, 500);
  onCleanup(() => {
    gone = true;
    window.clearInterval(timer);
    // The song ended and the next one takes over: what was sung is kept.
    void stop();
  });

  return (
    <Show when={allowed()}>
      <div class="mbl-karaoke-singer-bar">
        <Show
          when={recorder()}
          fallback={
            <Button
              variant="secondary"
              size="sm"
              data-tv-action=""
              disabled={status() === "starting" || status() === "saving"}
              onClick={() => void start()}
            >
              ⏺ Record
            </Button>
          }
        >
          <strong aria-live="off" style={{ color: "var(--danger, #ff6b6b)" }}>
            {`● ${clockText(lengthMs())}`}
          </strong>
          <Button variant="primary" size="sm" data-tv-action="" onClick={() => void stop()}>
            Stop and save
          </Button>
        </Show>
        <Show when={props.music && !recorder()}>
          <label>
            <input
              type="checkbox"
              checked={withMusic()}
              onChange={(e) => setWithMusic(e.currentTarget.checked)}
            />{" "}
            <span>Record the music too</span>
          </label>
        </Show>
      </div>
      <Show when={status() === "saving"}>
        <p role="status">Saving the recording…</p>
      </Show>
      <Show when={status() === "saved"}>
        <p role="status">Saved. You find it under Karaoke → Recordings.</p>
      </Show>
      <Show when={problem()}>
        <p role="alert" class="mbl-karaoke-problem">
          {problem()}
        </p>
      </Show>
      <Show when={status() !== "saving" && unsaved()}>
        {(taken) => (
          <div class="mbl-karaoke-singer-bar">
            <Button size="sm" onClick={() => void save(taken())}>
              Try again
            </Button>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                setUnsaved(null);
                setProblem("");
              }}
            >
              Discard the recording
            </Button>
          </div>
        )}
      </Show>
    </Show>
  );
}
