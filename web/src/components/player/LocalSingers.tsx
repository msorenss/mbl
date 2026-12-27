import { createEffect, createSignal, For, on, onCleanup, onMount, Show, untrack } from "solid-js";
import client from "../../api/client";
import { KaraokeRoomClient } from "../../utils/karaokeRoom";
import {
  type KaraokeLevel,
  KaraokeScorer,
  LEVEL_NAMES,
  storedLevel,
} from "../../utils/karaokeScore";
import {
  DEFAULT_MIC,
  listMicrophones,
  type MicChoice,
  micName,
  type OpenedMic,
  sameMic,
  storedDelay,
  storedMic,
} from "../../utils/microphones";
import { SingerMic } from "../../utils/singerMic";
import { Button } from "../ui";
import type { KaraokeSong } from "./KaraokeNotes";
import { micProblem } from "./KaraokeSinger";

/** Singers with a microphone on one device at most. */
export const MAX_LOCAL_SINGERS = 4;

/** A singer handed to the player of the room's next song. */
export interface CarriedSinger {
  memberId: string;
  name: string;
  mic: MicChoice;
  level: KaraokeLevel;
  voice: number;
}

interface Singer {
  memberId: string;
  name: () => string;
  setName: (name: string) => void;
  choice: () => MicChoice;
  setChoice: (mic: MicChoice) => void;
  level: () => KaraokeLevel;
  setLevel: (level: KaraokeLevel) => void;
  voice: () => number;
  setVoice: (voice: number) => void;
  problem: () => string | null;
  setProblem: (problem: string | null) => void;
  mic: SingerMic;
  link: KaraokeRoomClient;
  scorer: KaraokeScorer | null;
  singing: boolean;
  lastSample: number;
  reported: number;
  reportedAt: number;
}

/** Do two choices take the same sound? One whole device has both its sides. */
function overlap(a: MicChoice, b: MicChoice): boolean {
  return a.deviceId === b.deviceId && (a.side === "both" || b.side === "both" || a.side === b.side);
}

/** The named microphone behind what was opened as the default, so nobody else is offered it. */
function named(opened: OpenedMic | null, mics: readonly MicChoice[]): MicChoice {
  if (!opened) return DEFAULT_MIC;
  if (opened.used.deviceId) return opened.used;
  const track = opened.stream.getAudioTracks()[0];
  const id = track?.getSettings?.().deviceId;
  return (
    mics.find(
      (m) =>
        m.deviceId !== "" &&
        m.side === "both" &&
        // Chrome names the default "Default - <its name>".
        (m.deviceId === id || track?.label === m.label || track?.label.endsWith(` - ${m.label}`)),
    ) ?? DEFAULT_MIC
  );
}

/**
 * Several singers at the device that plays the song, each with a microphone. Each is a member of
 * the karaoke room, so names, teams, turns and results work as for people on their phones.
 * The microphones are listened to here only; the room gets the points.
 */
export default function LocalSingers(props: {
  code: string;
  /** The song's notes; null when it has none. */
  song: KaraokeSong | null;
  /** What `song` belongs to: points start over when it changes. */
  subject?: string;
  clock: () => number;
  playing: boolean;
  /** Semitones the song plays above its own key. */
  keyShift?: number;
  /** Singers from the previous song's player, still members of the room. */
  carried?: readonly CarriedSinger[];
  /** Told at each change who sings here, for the next song's player. */
  onSingers?: (singers: CarriedSinger[]) => void;
  /** The room goes on to the next song: the singers stay members when this closes. */
  carrying?: () => boolean;
}) {
  const [singers, setSingers] = createSignal<Singer[]>([]);
  const [mics, setMics] = createSignal<MicChoice[]>([DEFAULT_MIC]);
  const [problem, setProblem] = createSignal<string | null>(null);
  const [adding, setAdding] = createSignal(false);
  let gone = false;
  let frame = 0;
  let turn = 0;
  let count = 0;

  const refreshMics = async () => {
    const found = await listMicrophones();
    // The default is one of the others: once they have names, it would be offered twice.
    setMics(found.length > 1 ? found.filter((m) => m.deviceId) : found);
  };
  /** The microphones `singer` can have: theirs, and those nobody else has. */
  const free = (singer?: Singer) => {
    const taken = singers()
      .filter((s) => s !== singer)
      .map((s) => s.choice());
    const list = mics().filter((m) => !taken.some((t) => overlap(t, m)));
    const own = singer?.choice();
    return own && !list.some((m) => sameMic(m, own)) ? [own, ...list] : list;
  };

  const tell = () =>
    props.onSingers?.(
      untrack(singers).map((s) => ({
        memberId: s.memberId,
        name: s.name(),
        mic: s.choice(),
        level: s.level(),
        voice: s.voice(),
      })),
    );
  const announce = (s: Singer) =>
    s.link.send({
      type: "singer",
      name: s.name(),
      singing: s.singing,
      voice: s.voice(),
      level: s.level(),
      followsKey: true,
    });
  const newScorer = (s: Singer) => {
    const voices = props.song?.voices;
    const voice = voices?.[s.voice()] ?? voices?.[0];
    s.scorer = voice ? new KaraokeScorer(voice, s.level()) : null;
    s.lastSample = 0;
  };
  const startOver = (s: Singer) => {
    newScorer(s);
    s.reported = 0;
    s.link.send({ type: "score", score: 0 });
  };

  const tick = () => {
    frame = requestAnimationFrame(tick);
    if (!props.playing) return;
    turn += 1;
    const list = singers();
    list.forEach((s, i) => {
      // Finding a pitch takes time: from three singers on, half of them each frame.
      if (list.length > 2 && (turn + i) % 2 === 1) return;
      if (!s.singing || !s.scorer) return;
      const now = props.clock() - s.mic.latencyMs - storedDelay(s.choice().deviceId);
      const span = s.lastSample > 0 ? Math.min(100, Math.max(0, now - s.lastSample)) : 0;
      s.lastSample = now;
      const sung = s.mic.read().midi;
      const midi = sung === null ? null : sung - (props.keyShift ?? 0);
      if (span > 0) s.scorer.add(now, midi, span);
      const points = s.scorer.score();
      if (points !== s.reported && performance.now() - s.reportedAt > 500) {
        s.reported = points;
        s.reportedAt = performance.now();
        s.link.send({ type: "score", score: points });
      }
    });
  };

  const drop = (s: Singer) => {
    s.mic.stop();
    setSingers((all) => all.filter((x) => x !== s));
  };
  const make = (from: CarriedSinger, mic: SingerMic): Singer => {
    const [name, setName] = createSignal(from.name);
    const [choice, setChoice] = createSignal(from.mic);
    const [level, setLevel] = createSignal(from.level);
    const [voice, setVoice] = createSignal(from.voice);
    const [trouble, setTrouble] = createSignal<string | null>(null);
    const singer: Singer = {
      memberId: from.memberId,
      name,
      setName,
      choice,
      setChoice,
      level,
      setLevel,
      voice,
      setVoice,
      problem: trouble,
      setProblem: setTrouble,
      mic,
      link: new KaraokeRoomClient(
        { code: props.code, memberId: from.memberId },
        { onRoom: () => {}, onLeft: () => drop(singer) },
      ),
      scorer: null,
      singing: false,
      lastSample: 0,
      reported: 0,
      reportedAt: 0,
    };
    mic.onEnded = () => {
      const label = micName(choice());
      mic.stop();
      singer.singing = false;
      announce(singer);
      setTrouble(`${label} was disconnected.`);
      void refreshMics();
    };
    newScorer(singer);
    return singer;
  };

  /** Opens a microphone; says why in words when it cannot be used, null when it can. */
  const openFor = async (mic: SingerMic, choice: MicChoice): Promise<string | null | false> => {
    try {
      if (!(await mic.start(choice, false))) return false;
    } catch (error) {
      return micProblem(error, true);
    }
    if (mic.opened?.fellBack) {
      // The default may be another singer's.
      mic.stop();
      return `${choice.label} is not connected.`;
    }
    return null;
  };
  const listen = async (s: Singer) => {
    s.setProblem(null);
    const trouble = await openFor(s.mic, s.choice());
    if (trouble === false) return;
    s.singing = trouble === null;
    s.lastSample = 0;
    s.setProblem(trouble);
    announce(s);
  };

  let waiting: SingerMic | null = null;
  const add = async () => {
    if (adding()) return;
    setProblem(null);
    const secure = window.isSecureContext;
    if (!secure || !navigator.mediaDevices?.getUserMedia) {
      setProblem(micProblem(null, secure));
      return;
    }
    const list = free();
    const wanted = list.find((m) => sameMic(m, storedMic())) ?? list[0];
    if (!wanted) return;
    setAdding(true);
    const mic = new SingerMic();
    waiting = mic;
    try {
      const trouble = await openFor(mic, wanted);
      if (trouble === false) return;
      if (trouble !== null) {
        setProblem(trouble);
        return;
      }
      await refreshMics();
      const joined = await client
        .POST("/api/v1/karaoke/rooms/{code}/join", { params: { path: { code: props.code } } })
        .catch(() => null);
      if (!joined?.data) {
        mic.stop();
        if (!gone) setProblem("The singer could not join the room.");
        return;
      }
      count += 1;
      const singer = make(
        {
          memberId: joined.data.memberId,
          name: `Singer ${count}`,
          mic: named(mic.opened, mics()),
          level: storedLevel(),
          voice: 0,
        },
        mic,
      );
      if (gone) {
        mic.stop();
        void singer.link.leave();
        return;
      }
      singer.singing = true;
      announce(singer);
      setSingers((all) => [...all, singer]);
    } finally {
      waiting = null;
      setAdding(false);
    }
  };
  const remove = (s: Singer) => {
    drop(s);
    void s.link.leave();
  };

  onMount(() => {
    void refreshMics();
    const changed = () => void refreshMics();
    navigator.mediaDevices?.addEventListener?.("devicechange", changed);
    onCleanup(() => navigator.mediaDevices?.removeEventListener?.("devicechange", changed));
    const carried = (props.carried ?? []).map((from) => make(from, new SingerMic()));
    count = carried.length;
    setSingers(carried);
    for (const singer of carried) void listen(singer);
    frame = requestAnimationFrame(tick);
  });
  createEffect(on(() => singers().map((s) => [s.name(), s.choice(), s.level(), s.voice()]), tell));

  // New notes for the same song (its timing was changed) keep the points.
  let scored = untrack(() => props.subject);
  createEffect(
    on(
      () => [props.song, props.subject] as const,
      ([song, subject]) => {
        for (const s of singers()) {
          if (subject !== scored || !s.scorer || !song) startOver(s);
        }
        scored = subject;
      },
      { defer: true },
    ),
  );

  onCleanup(() => {
    gone = true;
    cancelAnimationFrame(frame);
    waiting?.stop();
    for (const s of singers()) {
      s.mic.stop();
      if (props.carrying?.()) s.link.close();
      else void s.link.leave();
    }
  });

  return (
    <section class="mbl-karaoke-local" aria-label="Microphones on this device">
      <small>Microphones on this device</small>
      <For each={singers()}>
        {(s) => (
          <div class="mbl-karaoke-local-singer">
            <input
              name="singer"
              aria-label="Name"
              maxLength={40}
              data-tv-action=""
              value={s.name()}
              onChange={(e) => {
                const name = e.currentTarget.value.trim();
                if (!name) {
                  e.currentTarget.value = s.name();
                  return;
                }
                s.setName(name);
                announce(s);
              }}
            />
            <select
              name="microphone"
              aria-label="Microphone"
              data-tv-action=""
              onChange={(e) => {
                const next = free(s)[Number(e.currentTarget.value)];
                if (!next) return;
                s.setChoice(next);
                void listen(s);
              }}
            >
              <For each={free(s)}>
                {(m, i) => (
                  <option value={i()} selected={sameMic(m, s.choice())}>
                    {micName(m)}
                  </option>
                )}
              </For>
            </select>
            <select
              name="level"
              aria-label="Level"
              data-tv-action=""
              value={s.level()}
              onChange={(e) => {
                s.setLevel(e.currentTarget.value as KaraokeLevel);
                announce(s);
                startOver(s);
              }}
            >
              <For each={Object.keys(LEVEL_NAMES) as KaraokeLevel[]}>
                {(name) => <option value={name}>{LEVEL_NAMES[name]}</option>}
              </For>
            </select>
            <Show when={(props.song?.voices.length ?? 0) > 1}>
              <select
                name="part"
                aria-label="Part"
                data-tv-action=""
                onChange={(e) => {
                  s.setVoice(Number(e.currentTarget.value));
                  announce(s);
                  startOver(s);
                }}
              >
                <For each={props.song?.voices ?? []}>
                  {(v, i) => (
                    <option value={i()} selected={i() === s.voice()}>
                      {v.name ?? `Singer ${i() + 1}`}
                    </option>
                  )}
                </For>
              </select>
            </Show>
            <Button variant="ghost" size="sm" data-tv-action="" onClick={() => remove(s)}>
              Remove
            </Button>
            <Show when={s.problem()}>
              {(text) => (
                <p class="mbl-karaoke-problem" role="status">
                  {text()}
                </p>
              )}
            </Show>
          </div>
        )}
      </For>
      <Show when={singers().length > 0 && !props.song}>
        <p>
          <small>This song has no notes, so singing gives no points.</small>
        </p>
      </Show>
      <Show when={singers().length < MAX_LOCAL_SINGERS && free().length > 0}>
        <Button
          variant="secondary"
          size="sm"
          data-tv-action=""
          disabled={adding()}
          onClick={() => void add()}
        >
          🎤 Add a singer
        </Button>
      </Show>
      <Show when={problem()}>
        {(text) => (
          <p class="mbl-karaoke-problem" role="status">
            {text()}
          </p>
        )}
      </Show>
    </section>
  );
}
