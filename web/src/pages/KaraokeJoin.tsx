import { useNavigate, useParams } from "@solidjs/router";
import { createSignal, onCleanup, Show } from "solid-js";
import client from "../api/client";
import LyricsPanel from "../components/LyricsPanel";
import { Leaderboard } from "../components/player/KaraokeHost";
import { Button } from "../components/ui";
import {
  cleanCode,
  type KaraokeRoom,
  KaraokeRoomClient,
  roomPositionMs,
} from "../utils/karaokeRoom";
import { readSignal, VoiceSender } from "../utils/karaokeVoice";

/**
 * A karaoke room on a phone, tablet, laptop or headset: the song plays on the host (a TV),
 * this device shows the lyrics, the pitch bars and the leaderboard on the room's clock, and
 * can sing for points with its own microphone.
 */
export default function KaraokeJoin() {
  const params = useParams();
  const navigate = useNavigate();
  const [code, setCode] = createSignal(cleanCode(params.code ?? ""));
  const [room, setRoom] = createSignal<KaraokeRoom | null>(null);
  const [memberId, setMemberId] = createSignal<string | null>(null);
  const [problem, setProblem] = createSignal<string | null>(null);
  const [left, setLeft] = createSignal<string | null>(null);
  const [now, setNow] = createSignal(0);
  let link: KaraokeRoomClient | null = null;
  const [onTv, setOnTv] = createSignal(false);
  const [voiceProblem, setVoiceProblem] = createSignal<string | null>(null);
  const hostId = () => room()?.members.find((m) => m.isHost)?.id;
  const voice = new VoiceSender((data) => {
    const to = hostId();
    if (to) link?.send({ type: "signal", to, data });
  });
  onCleanup(() => voice.stop());

  /** The voice on the TV's speakers, on and off. */
  const toggleVoice = async () => {
    setVoiceProblem(null);
    if (onTv()) {
      voice.stop();
      setOnTv(false);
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

  const join = async (wanted = code()) => {
    setProblem(null);
    const clean = cleanCode(wanted);
    if (clean.length < 4) return;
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
    link?.close();
    sessionStorage.setItem(`mbl.karaoke.${clean}`, res.data.memberId);
    setMemberId(res.data.memberId);
    setRoom(res.data.room);
    setLeft(null);
    if (params.code !== clean) navigate(`/karaoke/${clean}`, { replace: true });
    link = new KaraokeRoomClient(
      { code: clean, memberId: res.data.memberId },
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
    link.room = res.data.room;
  };
  if (code()) void join();

  const leave = async () => {
    voice.stop();
    setOnTv(false);
    if (link) sessionStorage.removeItem(`mbl.karaoke.${link.ref.code}`);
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
            <input
              aria-label="Room code"
              value={code()}
              onInput={(e) => setCode(cleanCode(e.currentTarget.value))}
              maxLength={8}
              autocomplete="off"
              autocapitalize="characters"
              inputMode="text"
            />
            <Button type="submit" variant="primary" disabled={code().length < 4}>
              Join
            </Button>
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
            <Show
              // A closed room unmounts the singer, which lets go of the microphone.
              when={!left() && (r().clock.playing || r().clock.positionMs > 0)}
              fallback={<p>Waiting for the song to start…</p>}
            >
              <LyricsPanel
                itemId={r().clock.itemId}
                timeMs={now()}
                mode="karaoke"
                clock={() => (link ? roomPositionMs(r().clock, link.clock.serverNow()) : now())}
                playing={r().clock.playing}
                remoteSound
                onSinging={(singing, voice) =>
                  link?.send({ type: "singer", name: "", singing, voice })
                }
                onScore={(score) => link?.send({ type: "score", score })}
              />
            </Show>
            <Show when={!left()}>
              <Button
                variant={onTv() ? "primary" : "ghost"}
                size="sm"
                aria-pressed={onTv()}
                onClick={() => void toggleVoice()}
              >
                {onTv() ? "🔊 Voice on the TV — stop" : "🔊 Sing on the TV"}
              </Button>
              <Show when={onTv()}>
                <p class="mbl-karaoke-voice-note">
                  <small>
                    Hold the phone close to your mouth and away from the TV, or it will howl.
                  </small>
                </p>
              </Show>
              <Show when={voiceProblem()}>{(text) => <p role="alert">{text()}</p>}</Show>
            </Show>
            <Leaderboard members={r().members} me={memberId() ?? undefined} />
          </>
        )}
      </Show>
    </div>
  );
}
