import { useLocation, useNavigate, useParams } from "@solidjs/router";
import { createEffect, createSignal, on, onCleanup, Show } from "solid-js";
import client from "../api/client";
import { KaraokeSongPicker } from "../components/KaraokeSongPicker";
import LyricsPanel from "../components/LyricsPanel";
import { Leaderboard, SingerQueue } from "../components/player/KaraokeHost";
import { TeamBoard, TeamPicker } from "../components/player/KaraokeTeams";
import KaraokeWinner from "../components/player/KaraokeWinner";
import { Button } from "../components/ui";
import { type FollowInfo, loadFollowInfo } from "../utils/followInfo";

/** The info is about the song the room is on now (a track, or a video by its key). */
function sameSong(
  info: FollowInfo | null | undefined,
  clock: { itemId: number; songKey?: string | null },
): boolean {
  return (
    !!info && info.itemId === clock.itemId && (info.songKey ?? null) === (clock.songKey ?? null)
  );
}

import {
  androidAppLink,
  cleanCode,
  clockText,
  GUEST_HEADER,
  initialJoinMode,
  type JoinMode,
  joinLink,
  type KaraokeRoom,
  KaraokeRoomClient,
  onAndroid,
  queuePlace,
  roomPositionMs,
  saveJoinMode,
} from "../utils/karaokeRoom";
import {
  readSignal,
  savedVoiceMode,
  saveVoiceMode,
  type VoiceMode,
  VoiceSender,
} from "../utils/karaokeVoice";

/**
 * A karaoke room on a phone, tablet, laptop or headset: the song plays on the host (a TV),
 * this device shows the lyrics, the pitch bars and the leaderboard on the room's clock, and
 * can sing for points with its own microphone. With `guest`, for people without an account
 * (when the host lets guests in): they give a name and get a token for this room only.
 */
export default function KaraokeJoin(props: { guest?: boolean }) {
  const params = useParams();
  const navigate = useNavigate();
  const location = useLocation();
  /** Follow the song (no microphone) or sing for points; from the link, else this device's last choice. */
  const [mode, setMode] = createSignal<JoinMode>(initialJoinMode(location.search));
  const chooseMode = (next: JoinMode) => {
    setMode(next);
    saveJoinMode(next);
    if (next === "follow") {
      voice.stop();
      setOnTv(false);
    }
  };
  const [info, setInfo] = createSignal<FollowInfo | null>(null);
  const [code, setCode] = createSignal(cleanCode(params.code ?? ""));
  const [room, setRoom] = createSignal<KaraokeRoom | null>(null);
  const [memberId, setMemberId] = createSignal<string | null>(null);
  const [problem, setProblem] = createSignal<string | null>(null);
  const [left, setLeft] = createSignal<string | null>(null);
  const [now, setNow] = createSignal(0);
  const [name, setName] = createSignal("");
  const [guestToken, setGuestToken] = createSignal<string | undefined>(undefined);
  /** The last result shown (or there when this device joined); a newer one is shown. */
  const [seenResult, setSeenResult] = createSignal(0);
  const page = () => (props.guest ? "sing" : "karaoke");
  let link: KaraokeRoomClient | null = null;
  const [onTv, setOnTv] = createSignal(false);
  const [voiceProblem, setVoiceProblem] = createSignal<string | null>(null);
  const hostId = () => room()?.members.find((m) => m.isHost)?.id;
  const voice = new VoiceSender((data) => {
    const to = hostId();
    if (to) link?.send({ type: "signal", to, data });
  });
  onCleanup(() => voice.stop());
  // Push to sing: in "hold" mode the voice goes out only while the button is held.
  const [voiceMode, setVoiceMode] = createSignal<VoiceMode>(savedVoiceMode());
  const [holding, setHolding] = createSignal(false);
  voice.setLive(voiceMode() === "open");
  const chooseVoiceMode = (mode: VoiceMode) => {
    setVoiceMode(mode);
    saveVoiceMode(mode);
    setHolding(false);
    voice.setLive(mode === "open");
  };
  const hold = (down: boolean) => {
    if (voiceMode() !== "hold") return;
    setHolding(down);
    voice.setLive(down);
  };

  /** The voice on the TV's speakers, on and off. */
  const toggleVoice = async () => {
    setVoiceProblem(null);
    if (onTv()) {
      voice.stop();
      setOnTv(false);
      setHolding(false);
      return;
    }
    if (!window.isSecureContext || !navigator.mediaDevices?.getUserMedia) {
      setVoiceProblem("The microphone needs an HTTPS address for MBL.");
      return;
    }
    try {
      await voice.start();
      setOnTv(true);
    } catch {
      voice.stop(false);
      setVoiceProblem("The microphone could not be used. Check the browser's permission.");
    }
  };

  // The host moved on to another song with a new player: connect the voice to that one.
  createEffect(
    on(
      () => {
        const clock = room()?.clock;
        return clock ? `${clock.itemId}:${clock.songKey ?? ""}` : null;
      },
      (song, before) => {
        if (!song || !before || song === before || !onTv()) return;
        void voice.reconnect().catch(() => {
          voice.stop(false);
          setOnTv(false);
        });
      },
    ),
  );

  // The song's position on this device, a few times a second.
  let frame = 0;
  const tick = () => {
    frame = requestAnimationFrame(tick);
    if (link?.room) setNow(link.positionMs());
  };
  frame = requestAnimationFrame(tick);
  onCleanup(() => {
    cancelAnimationFrame(frame);
    link?.close();
  });

  /** A guest's way in: a saved token for this room, or a new one for the name given. */
  const joinAsGuest = async (clean: string) => {
    const key = `mbl.karaoke.guest.${clean}`;
    const saved = sessionStorage.getItem(key);
    if (saved) {
      const res = await client.GET("/api/v1/karaoke/guest", {
        params: { header: { [GUEST_HEADER]: saved } },
      });
      const member = sessionStorage.getItem(`${key}.member`);
      if (res.data && res.data.code === clean && member) {
        return { memberId: member, token: saved, room: res.data };
      }
      sessionStorage.removeItem(key);
    }
    if (!name().trim()) return null;
    const res = await client.POST("/api/v1/karaoke/rooms/{code}/guest", {
      params: { path: { code: clean } },
      body: { name: name().trim() },
    });
    if (!res.data) {
      const status = res.response.status;
      setProblem(
        status === 409
          ? "This room is full."
          : status === 429
            ? "Too many tries. Wait a minute and try again."
            : "No room with that code, or the host does not let guests in.",
      );
      return null;
    }
    sessionStorage.setItem(key, res.data.token);
    sessionStorage.setItem(`${key}.member`, res.data.memberId);
    return res.data;
  };

  const join = async (wanted = code()) => {
    setProblem(null);
    const clean = cleanCode(wanted);
    if (clean.length < 4) return;
    if (props.guest) {
      const guest = await joinAsGuest(clean);
      if (!guest) return;
      connect(clean, guest.memberId, guest.room, guest.token);
      return;
    }
    // A reload of this page comes back as the same member while the room still has it.
    const saved = sessionStorage.getItem(`mbl.karaoke.${clean}`);
    const current = saved
      ? await client.GET("/api/v1/karaoke/rooms/{code}", { params: { path: { code: clean } } })
      : null;
    const res =
      saved && current?.data?.members.some((m) => m.id === saved)
        ? { data: { memberId: saved, room: current.data }, response: current.response }
        : await client.POST("/api/v1/karaoke/rooms/{code}/join", {
            params: { path: { code: clean } },
          });
    if (!res.data) {
      setProblem(
        res.response.status === 409
          ? "This room is full."
          : "No room with that code. Check the code on the TV.",
      );
      return;
    }
    sessionStorage.setItem(`mbl.karaoke.${clean}`, res.data.memberId);
    connect(clean, res.data.memberId, res.data.room);
  };

  const connect = (clean: string, member: string, joined: KaraokeRoom, token?: string) => {
    link?.close();
    setMemberId(member);
    setGuestToken(token);
    setRoom(joined);
    setSeenResult(joined.result?.id ?? 0);
    setLeft(null);
    if (params.code !== clean) navigate(`/${page()}/${clean}`, { replace: true });
    link = new KaraokeRoomClient(
      { code: clean, memberId: member, guestToken: token },
      {
        onRoom: setRoom,
        // Play, pause and seeks come as clock messages: keep the page's copy current.
        onClock: (clock) => setRoom((r) => (r ? { ...r, clock } : r)),
        onSignal: (_from, data) => {
          const signal = readSignal(data);
          if (signal) void voice.handle(signal).catch(() => undefined);
          if (signal?.kind === "bye") setOnTv(false);
        },
        onLeft: (reason) => {
          voice.stop(false);
          setOnTv(false);
          setLeft(reason);
        },
      },
    );
    link.room = joined;
  };
  // A guest needs a name first, unless this tab already joined the room.
  if (code() && (!props.guest || sessionStorage.getItem(`mbl.karaoke.guest.${code()}`))) {
    void join();
  }

  // The song's cover, artist and album; read again when the host moves on to another song.
  createEffect(
    on(
      () => [room()?.clock.itemId, guestToken(), room()?.clock.songKey ?? undefined] as const,
      ([itemId, token, songKey]) => {
        if (!itemId && !songKey) return;
        let current = true;
        void loadFollowInfo(itemId ?? 0, token, songKey)
          .then((next) => {
            if (!current) {
              if (next?.cover?.startsWith("blob:")) URL.revokeObjectURL(next.cover);
              return;
            }
            const old = info()?.cover;
            if (old?.startsWith("blob:")) URL.revokeObjectURL(old);
            setInfo(next);
          })
          .catch(() => undefined);
        onCleanup(() => {
          current = false;
        });
      },
    ),
  );
  onCleanup(() => {
    const old = info()?.cover;
    if (old?.startsWith("blob:")) URL.revokeObjectURL(old);
  });

  const leave = async () => {
    voice.stop();
    setOnTv(false);
    if (link) {
      sessionStorage.removeItem(`mbl.karaoke.${link.ref.code}`);
      sessionStorage.removeItem(`mbl.karaoke.guest.${link.ref.code}`);
      sessionStorage.removeItem(`mbl.karaoke.guest.${link.ref.code}.member`);
    }
    await link?.leave();
    link = null;
    setRoom(null);
    setMemberId(null);
  };

  return (
    <div class="mbl-karaoke-page">
      <Show
        when={room()}
        fallback={
          <form
            class="mbl-karaoke-enter"
            onSubmit={(e) => {
              e.preventDefault();
              void join();
            }}
          >
            <h1>Karaoke</h1>
            <p>Enter the code shown on the TV.</p>
            <Show when={props.guest && onAndroid() && code().length >= 4}>
              <p>
                <a
                  class="mbl-karaoke-app-link"
                  href={androidAppLink(joinLink(code(), window.location.origin, mode()))}
                >
                  Open in the MBL app
                </a>
              </p>
            </Show>
            <Show when={props.guest}>
              <input
                aria-label="Your name"
                placeholder="Your name"
                value={name()}
                onInput={(e) => setName(e.currentTarget.value)}
                maxLength={40}
                autocomplete="nickname"
              />
            </Show>
            <input
              aria-label="Room code"
              value={code()}
              onInput={(e) => setCode(cleanCode(e.currentTarget.value))}
              maxLength={8}
              autocomplete="off"
              autocapitalize="characters"
              inputMode="text"
            />
            <Button
              type="submit"
              variant="primary"
              disabled={code().length < 4 || (props.guest && !name().trim())}
            >
              Join
            </Button>
            <Show when={props.guest}>
              <p>
                <small>
                  <a href={`/login?next=${encodeURIComponent(`/karaoke/${code()}`)}`}>
                    Sign in instead
                  </a>
                </small>
              </p>
            </Show>
            <Show when={problem()}>{(text) => <p role="alert">{text()}</p>}</Show>
          </form>
        }
      >
        {(r) => (
          <>
            <header class="mbl-karaoke-page-head">
              <div>
                <small>{`Room ${r().code}`}</small>
                <strong>{r().title}</strong>
              </div>
              <Button variant="ghost" size="sm" onClick={() => void leave()}>
                Leave
              </Button>
            </header>
            <Show when={left()}>{(reason) => <p role="status">{reason()}</p>}</Show>
            <Show when={!left()}>
              <section class="mbl-follow-now" aria-label="Now playing">
                <Show when={sameSong(info(), r().clock) ? info()?.cover : undefined}>
                  {(cover) => <img src={cover()} alt="" width={96} height={96} />}
                </Show>
                <div>
                  <Show
                    when={
                      sameSong(info(), r().clock)
                        ? [info()?.artist, info()?.album].filter(Boolean).join(" · ")
                        : ""
                    }
                  >
                    {(line) => <small>{line()}</small>}
                  </Show>
                  <Show
                    when={sameSong(info(), r().clock) ? info()?.durationMs : undefined}
                    fallback={<small>{clockText(now())}</small>}
                  >
                    {(duration) => (
                      <>
                        <progress
                          max={duration()}
                          value={Math.min(now(), duration())}
                          aria-label="Song progress"
                        />
                        <small>{`${clockText(now())} / ${clockText(duration())}`}</small>
                      </>
                    )}
                  </Show>
                </div>
              </section>
              <fieldset class="mbl-karaoke-voice-mode mbl-follow-mode">
                <legend>
                  <small>Take part</small>
                </legend>
                <label>
                  <input
                    type="radio"
                    name="join-mode"
                    checked={mode() === "follow"}
                    onChange={() => chooseMode("follow")}
                  />{" "}
                  Follow
                </label>
                <label>
                  <input
                    type="radio"
                    name="join-mode"
                    checked={mode() === "sing"}
                    onChange={() => chooseMode("sing")}
                  />{" "}
                  Sing
                </label>
              </fieldset>
            </Show>
            <Show
              // A closed room unmounts the singer, which lets go of the microphone.
              when={!left() && (r().clock.playing || r().clock.positionMs > 0)}
              fallback={<p>Waiting for the song to start…</p>}
            >
              <Show
                when={mode() === "sing"}
                fallback={
                  // Following: the lyrics line by line, without the microphone.
                  <LyricsPanel
                    itemId={r().clock.itemId}
                    songKey={r().clock.songKey ?? undefined}
                    timeMs={now()}
                    mode="inline"
                    clock={() => (link ? roomPositionMs(r().clock, link.clock.serverNow()) : now())}
                    playing={r().clock.playing}
                    guestToken={guestToken()}
                  />
                }
              >
                <LyricsPanel
                  itemId={r().clock.itemId}
                  songKey={r().clock.songKey ?? undefined}
                  timeMs={now()}
                  mode="karaoke"
                  clock={() => (link ? roomPositionMs(r().clock, link.clock.serverNow()) : now())}
                  playing={r().clock.playing}
                  remoteSound
                  keyShift={r().key ?? 0}
                  guestToken={guestToken()}
                  onSinging={(singing, voice, level) =>
                    link?.send({
                      type: "singer",
                      name: "",
                      singing,
                      voice,
                      level,
                      followsKey: true,
                    })
                  }
                  onScore={(score) => link?.send({ type: "score", score })}
                />
              </Show>
            </Show>
            <Show when={!left() && mode() === "sing"}>
              <Button
                variant={onTv() ? "primary" : "ghost"}
                size="sm"
                aria-pressed={onTv()}
                onClick={() => void toggleVoice()}
              >
                {onTv() ? "🔊 Voice on the TV — stop" : "🔊 Sing on the TV"}
              </Button>
              <Show when={onTv()}>
                <fieldset class="mbl-karaoke-voice-mode">
                  <legend>
                    <small>Send your voice</small>
                  </legend>
                  <label>
                    <input
                      type="radio"
                      name="voice-mode"
                      checked={voiceMode() === "open"}
                      onChange={() => chooseVoiceMode("open")}
                    />
                    <span>Always on</span>
                  </label>
                  <label>
                    <input
                      type="radio"
                      name="voice-mode"
                      checked={voiceMode() === "hold"}
                      onChange={() => chooseVoiceMode("hold")}
                    />
                    <span>Hold to sing</span>
                  </label>
                </fieldset>
                <Show when={voiceMode() === "hold"}>
                  <Button
                    class="mbl-karaoke-hold"
                    size="lg"
                    variant={holding() ? "primary" : "secondary"}
                    aria-pressed={holding()}
                    onPointerDown={(e) => {
                      e.currentTarget.setPointerCapture?.(e.pointerId);
                      hold(true);
                    }}
                    onPointerUp={() => hold(false)}
                    onPointerCancel={() => hold(false)}
                    onKeyDown={(e) => {
                      if ((e.key === " " || e.key === "Enter") && !e.repeat) {
                        e.preventDefault();
                        hold(true);
                      }
                    }}
                    onKeyUp={(e) => {
                      if (e.key === " " || e.key === "Enter") hold(false);
                    }}
                    onBlur={() => hold(false)}
                    onContextMenu={(e) => e.preventDefault()}
                  >
                    {holding() ? "🎤 Singing…" : "🎤 Hold to sing"}
                  </Button>
                </Show>
                <p class="mbl-karaoke-voice-note">
                  <small>
                    Hold the phone close to your mouth and away from the TV, or it will howl.
                  </small>
                </p>
              </Show>
              <Show when={voiceProblem()}>{(text) => <p role="alert">{text()}</p>}</Show>
            </Show>
            <Show when={!left() && mode() === "sing"}>
              <Show
                when={queuePlace(r(), memberId() ?? undefined) >= 0}
                fallback={
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => link?.send({ type: "queue", join: true })}
                  >
                    Sing next
                  </Button>
                }
              >
                <p role="status">
                  {queuePlace(r(), memberId() ?? undefined) === 0
                    ? "You're next!"
                    : `${queuePlace(r(), memberId() ?? undefined)} before you`}{" "}
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => link?.send({ type: "queue", join: false })}
                  >
                    Leave the queue
                  </Button>
                </p>
              </Show>
              <SingerQueue room={r()} me={memberId() ?? undefined} />
            </Show>
            <Show when={!left() && mode() === "sing"}>
              <TeamPicker
                room={r()}
                me={memberId() ?? undefined}
                onTeam={(team) => link?.send({ type: "team", team })}
              />
            </Show>
            <TeamBoard room={r()} me={memberId() ?? undefined} />
            <Leaderboard members={r().members} me={memberId() ?? undefined} />
            <Show when={!props.guest && !left()}>
              <KaraokeSongPicker
                room={r()}
                me={memberId() ?? undefined}
                send={(message) => link?.send(message)}
              />
            </Show>
            <Show when={r().result && r().result?.id !== seenResult() ? r().result : null}>
              {(result) => (
                <KaraokeWinner
                  result={result()}
                  me={memberId() ?? undefined}
                  onClose={() => setSeenResult(result().id)}
                />
              )}
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}
