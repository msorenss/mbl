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
import { useOptionalPlayer } from "../../context/PlayerContext";
import { audioGraph, wakeAudioGraph } from "../../utils/audioGraph";
import {
  joinLink,
  type KaraokeMember,
  type KaraokeQueuedSong,
  type KaraokeRoom,
  KaraokeRoomClient,
  leaderboard,
  memberColour,
  queuedMembers,
} from "../../utils/karaokeRoom";
import { LEVEL_NAMES } from "../../utils/karaokeScore";
import { readSignal, VoiceMixer, voiceLevel } from "../../utils/karaokeVoice";
import { Button } from "../ui";
import type { KaraokeSong } from "./KaraokeNotes";
import { TeamBoard, TeamSetup } from "./KaraokeTeams";
import KaraokeWinner from "./KaraokeWinner";
import LocalSingers, { type CarriedSinger } from "./LocalSingers";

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
                <span class="mbl-karaoke-dot" style={{ background: memberColour(member) }} />
                {member.name}
              </li>
            )}
          </For>
        </ol>
      </div>
    </Show>
  );
}

/** A queued song's name as people read it: "Artist – Title". */
export function songName(song: Pick<KaraokeQueuedSong, "title" | "artist">): string {
  return song.artist ? `${song.artist} – ${song.title}` : song.title;
}

/** The address of a queued video (`youtube:<id>`). */
export function songUrl(song: Pick<KaraokeQueuedSong, "songKey">): string | null {
  const id = song.songKey?.startsWith("youtube:") ? song.songKey.slice("youtube:".length) : "";
  return id ? `https://www.youtube.com/watch?v=${id}` : null;
}

/**
 * Songs waiting their turn (karaoke K7 Y6c), the next first. The host may move and take off
 * any song; a member, the songs they added.
 */
export function SongQueue(props: {
  room: KaraokeRoom;
  me?: string;
  host?: boolean;
  onRemove?: (id: number) => void;
  onMoveUp?: (id: number, to: number) => void;
}) {
  return (
    <Show when={(props.room.songs ?? []).length > 0}>
      <div class="mbl-karaoke-queue">
        <small>Songs up next</small>
        <ol>
          <For each={props.room.songs ?? []}>
            {(song, index) => (
              <li data-me={song.addedBy === props.me ? "true" : undefined}>
                <span style={{ flex: "1 1 auto", "min-width": "0" }}>
                  {songName(song)}
                  <small style={{ display: "block", opacity: 0.75 }}>
                    {[song.songKey ? "YouTube" : undefined, song.addedByName]
                      .filter(Boolean)
                      .join(" · ")}
                  </small>
                </span>
                <Show when={props.host && index() > 0}>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label="Move up"
                    onClick={() => props.onMoveUp?.(song.id, index() - 1)}
                  >
                    ↑
                  </Button>
                </Show>
                <Show when={props.host || song.addedBy === props.me}>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label="Take off the queue"
                    onClick={() => props.onRemove?.(song.id)}
                  >
                    ✕
                  </Button>
                </Show>
              </li>
            )}
          </For>
        </ol>
      </div>
    </Show>
  );
}

/** The singers whose apps take no notice of the key, by name. */
export function cannotFollowKey(members: readonly KaraokeMember[]): string[] {
  return members.filter((m) => (m.singing || m.score > 0) && !m.followsKey).map((m) => m.name);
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
              <span class="mbl-karaoke-dot" style={{ background: memberColour(member) }} />
              {member.singing ? "🎤 " : ""}
              {props.voices?.includes(member.id) ? "🔊 " : ""}
              {member.name}
              <Show when={member.level && member.level !== "normal"}>
                <small class="mbl-karaoke-level">{LEVEL_NAMES[member.level ?? "normal"]}</small>
              </Show>
            </span>
            <strong>{member.score.toLocaleString()}</strong>
          </li>
        )}
      </For>
    </ol>
  );
}

/**
 * A volume for each singer whose voice plays on the host. The rows follow the member ids, not
 * the member objects: those are new at every score, and a slider being dragged must stay.
 */
export function VoiceLevels(props: {
  members: readonly KaraokeMember[];
  voices: readonly string[];
  levels: Readonly<Record<string, number>>;
  onLevel: (id: string, level: number) => void;
}) {
  return (
    <For each={props.voices.filter((id) => props.members.some((m) => m.id === id))}>
      {(id) => {
        const member = () => props.members.find((m) => m.id === id);
        return (
          <label class="mbl-karaoke-voices mbl-karaoke-voice-level">
            <span>
              <span
                class="mbl-karaoke-dot"
                style={{ background: memberColour(member() ?? { colour: 0 }) }}
              />
              {member()?.name}
            </span>
            <input
              type="range"
              min="0"
              max="2"
              step="0.05"
              aria-label={`Volume for ${member()?.name ?? ""}`}
              value={props.levels[id] ?? 1}
              onInput={(e) => props.onLevel(id, voiceLevel(Number(e.currentTarget.value)))}
            />
          </label>
        );
      }}
    </For>
  );
}

/**
 * The playing device as a karaoke room's host: opens the room, shows its code and a QR code
 * for phones, sends the song's position every second and on play, pause and seek, and shows
 * the singers' live scores.
 */
/**
 * A room handed from one player to the next: the player is made anew for each title in a queue
 * (an album, a playlist, a book's parts), and the room would close with the old one. The old
 * panel only disconnects; the next one takes the room over as the same host member.
 */
type CarriedRoom = {
  code: string;
  memberId: string;
  follow: boolean;
  at: number;
  /** The volumes set for the voices, which stay the same for the next song. */
  voiceVolume?: number;
  levels?: Record<string, number>;
  /** Singers with a microphone at this device. */
  singers?: CarriedSinger[];
};
let carryNext = false;
let carried: CarriedRoom | null = null;

/** Called before the player moves on to the next title of its queue. */
export function carryRoomToNextTitle() {
  carryNext = true;
  // Nothing took it (the queue ended): forget the wish.
  window.setTimeout(() => {
    carryNext = false;
  }, 2000);
}

/** A room the previous player handed over, if it was within the last half minute. */
export function carriedRoom(): CarriedRoom | null {
  // A video's stream can take a while to start (its player hosts once it plays).
  return carried && Date.now() - carried.at < 90_000 ? carried : null;
}

function takeCarriedRoom(): CarriedRoom | null {
  const room = carriedRoom();
  carried = null;
  return room;
}

export default function KaraokeHost(props: {
  itemId: number;
  /** A video from a site instead of a library track (`youtube:<id>`, karaoke K7). */
  songKey?: string;
  clock: () => number;
  playing: boolean;
  /** Semitones the song plays above its own key: the singers' devices follow it. */
  keyShift?: number;
  /** The song's notes, for singers with a microphone at this device. */
  notes?: KaraokeSong | null;
  /** The player's media element: singers' voices are mixed into its audio graph. */
  media?: () => HTMLMediaElement | undefined;
  /** Opened to let other devices follow the song (lyrics and progress), not to sing. */
  follow?: boolean;
  onClose: () => void;
  /**
   * Called before the room's next song plays somewhere else (a track in the player, a video
   * in WebTV): the parent closes its own player, so the room goes with the song.
   */
  onLeaveForSong?: () => void;
}) {
  const player = useOptionalPlayer();
  const mode = () => (props.follow ? "follow" : undefined);
  const [room, setRoom] = createSignal<KaraokeRoom | null>(null);
  const [qr, setQr] = createSignal<string | null>(null);
  const [problem, setProblem] = createSignal<string | null>(null);
  const [voices, setVoices] = createSignal<string[]>([]);
  const [voiceVolume, setVoiceVolume] = createSignal(0.9);
  /** Each singer's level as shown on the sliders; the mixer keeps the same numbers. */
  const [levels, setLevels] = createSignal<Record<string, number>>({});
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
    for (const [id, level] of Object.entries(levels())) mixer.setMemberVolume(id, level);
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
    () => props.songKey ?? props.itemId,
    async (song) => {
      const res =
        typeof song === "string"
          ? await client.GET("/api/v1/online/songs/{key}/karaoke/scores", {
              params: { path: { key: song } },
            })
          : await client.GET("/api/v1/items/{id}/karaoke/scores", {
              params: { path: { id: song } },
            });
      return res.data ?? [];
    },
  );
  /**
   * Gives the room the key the song plays in, when it has another. Said again at each answer
   * until it is right, but only once the room is on this song: a new one starts in its own key.
   */
  const sendKey = () => {
    const now = room();
    const semitones = props.keyShift ?? 0;
    if (!now || (now.key ?? 0) === semitones) return;
    const here = props.songKey
      ? now.clock.songKey === props.songKey
      : !now.clock.songKey && now.clock.itemId === props.itemId;
    if (here) link?.send({ type: "key", semitones });
  };
  const onRoom = (next: KaraokeRoom) => {
    if (next.result && next.result.id !== room()?.result?.id) void refetchScores();
    setRoom(next);
    sendKey();
    mixer?.keepOnly(next.members.map((m) => m.id));
  };

  const report = () =>
    link?.send({
      type: "clock",
      itemId: props.songKey ? 0 : props.itemId,
      songKey: props.songKey,
      positionMs: Math.round(props.clock()),
      playing: props.playing,
    });

  /** Singers at this device: those the last player handed over, then as they are now. */
  let singers: CarriedSinger[] = [];

  let membership: { room: KaraokeRoom; memberId: string } | null = null;
  /** The handed-over room while its host is still this account's member; else a new room. */
  const openRoom = async () => {
    const handed = takeCarriedRoom();
    if (handed) {
      const res = await client.GET("/api/v1/karaoke/rooms/{code}", {
        params: { path: { code: handed.code } },
      });
      const host = res.data?.members.find((m) => m.isHost);
      if (res.data && host?.id === handed.memberId) {
        setVoiceVolume(handed.voiceVolume ?? 0.9);
        setLevels(handed.levels ?? {});
        const members = res.data.members.map((m) => m.id);
        singers = (handed.singers ?? []).filter((s) => members.includes(s.memberId));
        return { room: res.data, memberId: host.id };
      }
    }
    const res = await client.POST("/api/v1/karaoke/rooms", {
      body: props.songKey
        ? { songKey: props.songKey, positionMs: Math.round(props.clock()) }
        : { itemId: props.itemId, positionMs: Math.round(props.clock()) },
    });
    return res.data ?? null;
  };

  onMount(async () => {
    const opened = await openRoom();
    if (!opened) {
      setProblem("The karaoke room could not be opened.");
      return;
    }
    membership = opened;
    setRoom(membership.room);
    link = new KaraokeRoomClient(
      { code: opened.room.code, memberId: opened.memberId },
      { onRoom, onSignal, onLeft: () => props.onClose() },
    );
    report();
    // The song played to its end: show and keep the scores.
    const el = props.media?.();
    const finished = () => link?.send({ type: "finished" });
    el?.addEventListener("ended", finished);
    onCleanup(() => el?.removeEventListener("ended", finished));
    const code = await client
      .POST("/api/v1/qr", {
        body: { text: joinLink(opened.room.code, undefined, mode()) },
        parseAs: "blob",
      })
      .catch(() => null);
    if (code?.data instanceof Blob) setQr(URL.createObjectURL(code.data));
  });

  /** Plays the next queued song: the room goes over to the player that plays it. */
  const playSong = (song: KaraokeQueuedSong) => {
    if (!player) return;
    const url = songUrl(song);
    carryRoomToNextTitle();
    props.onLeaveForSong?.();
    if (song.songKey && url) player.playVideo(url, songName(song));
    else if (!song.songKey && song.itemId)
      player.playItem({
        itemId: song.itemId,
        title: song.title,
        subtitle: song.artist ?? undefined,
        karaoke: true,
      });
  };
  const isPlaying = (song: KaraokeQueuedSong) =>
    song.songKey ? song.songKey === props.songKey : !props.songKey && song.itemId === props.itemId;

  createEffect(on(() => props.keyShift, sendKey, { defer: true }));
  const timer = window.setInterval(report, 1000);
  // Play, pause, a seek (a jump in position) or the next song: tell the room at once.
  createEffect(
    on(() => [props.playing, props.itemId, props.songKey] as const, report, { defer: true }),
  );
  onCleanup(() => {
    window.clearInterval(timer);
    const url = qr();
    if (url) URL.revokeObjectURL(url);
    mixer?.close();
    if (carryNext && membership) {
      // The next title takes the room over; phones stay in it.
      carryNext = false;
      carried = {
        code: membership.room.code,
        memberId: membership.memberId,
        follow: !!props.follow,
        at: Date.now(),
        voiceVolume: voiceVolume(),
        levels: levels(),
        singers,
      };
      link?.close();
      return;
    }
    void link?.leave();
  });

  return (
    <aside
      class="mbl-karaoke-host"
      aria-label={props.follow ? "Follow on another device" : "Karaoke room"}
    >
      <header>
        <strong>{props.follow ? "Follow on another device" : "Karaoke room"}</strong>
        <Button variant="ghost" size="sm" data-tv-action="last" onClick={() => props.onClose()}>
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
                <small>{joinLink(r().code, undefined, mode()).replace(/^https?:\/\//, "")}</small>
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
              <TeamBoard room={r()} />
              <Leaderboard members={r().members} voices={voices()} />
              <Show when={!props.follow}>
                <For each={cannotFollowKey(r().members)}>
                  {(name) => (
                    <small>
                      {`${name}'s app cannot follow a changed key and would get the wrong points.`}
                    </small>
                  )}
                </For>
              </Show>
            </Show>
            <Show when={!props.follow}>
              <TeamSetup
                room={r()}
                onCount={(count) => link?.send({ type: "teams", count })}
                onMove={(memberId, team) => link?.send({ type: "team", team, memberId })}
              />
            </Show>
            <Show when={!props.follow}>
              <LocalSingers
                code={r().code}
                song={props.notes ?? null}
                subject={props.songKey ?? String(props.itemId)}
                clock={props.clock}
                playing={props.playing}
                keyShift={r().key ?? 0}
                carried={singers}
                onSingers={(list) => {
                  singers = list;
                }}
                carrying={() => carryNext}
              />
            </Show>
            <SongQueue
              room={r()}
              me={membership?.memberId}
              host
              onRemove={(id) => link?.send({ type: "removeSong", id })}
              onMoveUp={(id, to) => link?.send({ type: "moveSong", id, to })}
            />
            <Show when={(r().songs ?? []).find((s) => !isPlaying(s))}>
              {(next) => (
                <Button size="sm" data-tv-action="" onClick={() => playSong(next())}>
                  {`Play next: ${songName(next())}`}
                </Button>
              )}
            </Show>
            <SingerQueue room={r()} />
            <Show when={r().queue.length > 0}>
              <Button
                variant="secondary"
                size="sm"
                data-tv-action=""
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
                        <span>
                          {entry.name}
                          <Show when={entry.level && entry.level !== "normal"}>
                            <small class="mbl-karaoke-level">
                              {LEVEL_NAMES[entry.level ?? "normal"]}
                            </small>
                          </Show>
                        </span>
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
              <VoiceLevels
                members={r().members}
                voices={voices()}
                levels={levels()}
                onLevel={(id, level) => {
                  setLevels((all) => ({ ...all, [id]: level }));
                  mixer?.setMemberVolume(id, level);
                }}
              />
            </Show>
          </>
        )}
      </Show>
    </aside>
  );
}
