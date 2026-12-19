import { createEffect, createSignal, For, on, onCleanup, onMount, Show } from "solid-js";
import client from "../../api/client";
import {
  joinLink,
  type KaraokeMember,
  type KaraokeRoom,
  KaraokeRoomClient,
  leaderboard,
} from "../../utils/karaokeRoom";
import { Button } from "../ui";

/** Members on the leaderboard, highest first, with who is singing now. */
export function Leaderboard(props: { members: readonly KaraokeMember[]; me?: string }) {
  return (
    <ol class="mbl-karaoke-board">
      <For each={leaderboard(props.members).filter((m) => m.singing || m.score > 0)}>
        {(member) => (
          <li data-me={member.id === props.me ? "true" : undefined}>
            <span>
              {member.singing ? "🎤 " : ""}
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
  onClose: () => void;
}) {
  const [room, setRoom] = createSignal<KaraokeRoom | null>(null);
  const [qr, setQr] = createSignal<string | null>(null);
  const [problem, setProblem] = createSignal<string | null>(null);
  let link: KaraokeRoomClient | null = null;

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
      { onRoom: setRoom, onLeft: () => props.onClose() },
    );
    report();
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
              when={r().members.some((m) => m.singing || m.score > 0)}
              fallback={
                <p>
                  <small>{`${r().members.length - 1} joined · nobody is singing yet`}</small>
                </p>
              }
            >
              <Leaderboard members={r().members} />
            </Show>
          </>
        )}
      </Show>
    </aside>
  );
}
