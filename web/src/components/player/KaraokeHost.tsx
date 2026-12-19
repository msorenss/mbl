import {
  createEffect,
  createResource,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import client from "../../api/client";
import { audioGraph, wakeAudioGraph } from "../../utils/audioGraph";
import {
  joinLink,
  type KaraokeMember,
  type KaraokeRoom,
  KaraokeRoomClient,
  leaderboard,
  queuedMembers,
  singerColour,
} from "../../utils/karaokeRoom";
import { readSignal, VoiceMixer } from "../../utils/karaokeVoice";
import { Button } from "../ui";
import KaraokeWinner from "./KaraokeWinner";

/** Who waits for a turn, the next singer first. */
export function SingerQueue(props: { room: KaraokeRoom; me?: string }) {
  return (
    <Show when={props.room.queue.length > 0}>
      <div class="mbl-karaoke-queue">
        <small>Up next</small>
        <ol>
          <For each={queuedMembers(props.room)}>
            {(member) => (
              <li data-me={member.id === props.me ? "true" : undefined}>
                <span class="mbl-karaoke-dot" style={{ background: singerColour(member.colour) }} />
                {member.name}
              </li>
            )}
          </For>
        </ol>
      </div>
    </Show>
  );
}

/** Members on the leaderboard, highest first, with who is singing now. */
export function Leaderboard(props: {
  members: readonly KaraokeMember[];
  me?: string;
  /** Members whose voice plays on the host's speakers. */
  voices?: readonly string[];
}) {
  return (
    <ol class="mbl-karaoke-board">
      <For
        each={leaderboard(props.members).filter(
          (m) => m.singing || m.score > 0 || props.voices?.includes(m.id),
        )}
      >
        {(member) => (
          <li data-me={member.id === props.me ? "true" : undefined}>
            <span>
              <span class="mbl-karaoke-dot" style={{ background: singerColour(member.colour) }} />
              {member.singing ? "🎤 " : ""}
              {props.voices?.includes(member.id) ? "🔊 " : ""}
              {member.name}
            </span>
            <strong>{member.score.toLocaleString()}</strong>
          </li>
        )}
      </For>
    </ol>
  );
}

/**
 * The playing device as a karaoke room's host: opens the room, shows its code and a QR code
 * for phones, sends the song's position every second and on play, pause and seek, and shows
 * the singers' live scores.
 */
export default function KaraokeHost(props: {
  itemId: number;
  clock: () => number;
  playing: boolean;
  /** The player's media element: singers' voices are mixed into its audio graph. */
  media?: () => HTMLMediaElement | undefined;
  onClose: () => void;
}) {
  const [room, setRoom] = createSignal<KaraokeRoom | null>(null);
  const [qr, setQr] = createSignal<string | null>(null);
  const [problem, setProblem] = createSignal<string | null>(null);
  const [voices, setVoices] = createSignal<string[]>([]);
  const [voiceVolume, setVoiceVolume] = createSignal(0.9);
  /** The last result shown; a newer one opens the winner screen. */
  const [seenResult, setSeenResult] = createSignal(0);
  let link: KaraokeRoomClient | null = null;
  let mixer: VoiceMixer | null = null;

  /** Made when the first singer offers a voice, so a room without voices changes nothing. */
  const voiceMixer = (): VoiceMixer | null => {
    if (mixer) return mixer;
    const el = props.media?.();
    const graph = el ? audioGraph(el) : null;
    if (!graph) return null;
    wakeAudioGraph(graph);
    mixer = new VoiceMixer(
      graph.ctx,
      graph.analyser,
      (to, data) => link?.send({ type: "signal", to, data }),
      setVoices,
    );
    mixer.setVolume(voiceVolume());
    return mixer;
  };
  const onSignal = (from: string, data: unknown) => {
    const signal = readSignal(data);
    if (!signal) return;
    void voiceMixer()
      ?.handle(from, signal)
      .catch(() => mixer?.drop(from));
  };
  const [highScores, { refetch: refetchScores }] = createResource(
    () => props.itemId,
    async (id) => {
      const res = await client.GET("/api/v1/items/{id}/karaoke/scores", {
        params: { path: { id } },
      });
      return res.data ?? [];
    },
  );
  const onRoom = (next: KaraokeRoom) => {
    if (next.result && next.result.id !== room()?.result?.id) void refetchScores();
    setRoom(next);
    mixer?.keepOnly(next.members.map((m) => m.id));
  };

  const report = () =>
    link?.send({
      type: "clock",
      itemId: props.itemId,
      positionMs: Math.round(props.clock()),
      playing: props.playing,
    });

  onMount(async () => {
    const res = await client.POST("/api/v1/karaoke/rooms", {
      body: { itemId: props.itemId, positionMs: Math.round(props.clock()) },
    });
    if (!res.data) {
      setProblem("The karaoke room could not be opened.");
      return;
    }
    const membership = res.data;
    setRoom(membership.room);
    link = new KaraokeRoomClient(
      { code: membership.room.code, memberId: membership.memberId },
      { onRoom, onSignal, onLeft: () => props.onClose() },
    );
    report();
    // The song played to its end: show and keep the scores.
    const el = props.media?.();
    const finished = () => link?.send({ type: "finished" });
    el?.addEventListener("ended", finished);
    onCleanup(() => el?.removeEventListener("ended", finished));
    const code = await client
      .POST("/api/v1/qr", { body: { text: joinLink(membership.room.code) }, parseAs: "blob" })
      .catch(() => null);
    if (code?.data instanceof Blob) setQr(URL.createObjectURL(code.data));
  });

  const timer = window.setInterval(report, 1000);
  // Play, pause, a seek (a jump in position) or the next song: tell the room at once.
  createEffect(on(() => [props.playing, props.itemId] as const, report, { defer: true }));
  onCleanup(() => {
    window.clearInterval(timer);
    const url = qr();
    if (url) URL.revokeObjectURL(url);
    mixer?.close();
    void link?.leave();
  });

  return (
    <aside class="mbl-karaoke-host" aria-label="Karaoke room">
      <header>
        <strong>Karaoke room</strong>
        <Button variant="ghost" size="sm" onClick={() => props.onClose()}>
          Close room
        </Button>
      </header>
      <Show when={problem()}>{(text) => <p>{text()}</p>}</Show>
      <Show when={room()}>
        {(r) => (
          <>
            <div class="mbl-karaoke-join">
              <Show when={qr()}>
                {(src) => <img src={src()} alt="QR code to join the karaoke room" />}
              </Show>
              <div>
                <small>Join on your phone</small>
                <span class="mbl-karaoke-code">{r().code}</span>
                <small>{joinLink(r().code).replace(/^https?:\/\//, "")}</small>
              </div>
            </div>
            <Show
              when={r().members.some((m) => m.singing || m.score > 0) || voices().length > 0}
              fallback={
                <p>
                  <small>{`${r().members.length - 1} joined · nobody is singing yet`}</small>
                </p>
              }
            >
              <Leaderboard members={r().members} voices={voices()} />
            </Show>
            <SingerQueue room={r()} />
            <Show when={r().queue.length > 0}>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => link?.send({ type: "nextSinger" })}
              >
                Next singer
              </Button>
            </Show>
            <label class="mbl-karaoke-voices">
              <input
                type="checkbox"
                class="mbl-switch"
                checked={r().guests}
                onChange={(e) => link?.send({ type: "guests", allowed: e.currentTarget.checked })}
              />
              <span>Guests without an account may join</span>
            </label>
            <Show when={(highScores() ?? []).length > 0}>
              <div class="mbl-karaoke-queue">
                <small>Best on this song</small>
                <ol class="mbl-karaoke-scores">
                  <For each={(highScores() ?? []).slice(0, 3)}>
                    {(entry) => (
                      <li>
                        <span>{entry.name}</span>
                        <strong>{entry.score.toLocaleString()}</strong>
                      </li>
                    )}
                  </For>
                </ol>
              </div>
            </Show>
            <Show when={r().result && r().result?.id !== seenResult() ? r().result : null}>
              {(result) => (
                <KaraokeWinner result={result()} onClose={() => setSeenResult(result().id)} />
              )}
            </Show>
            <Show when={voices().length > 0}>
              <label class="mbl-karaoke-voices">
                <span>Voices</span>
                <input
                  type="range"
                  min="0"
                  max="1.5"
                  step="0.05"
                  value={voiceVolume()}
                  onInput={(e) => {
                    const volume = Number(e.currentTarget.value);
                    setVoiceVolume(volume);
                    mixer?.setVolume(volume);
                  }}
                />
              </label>
            </Show>
          </>
        )}
      </Show>
    </aside>
  );
}
