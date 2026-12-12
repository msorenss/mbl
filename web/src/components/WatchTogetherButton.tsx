import { createSignal, Show } from "solid-js";
import client from "../api/client";
import { usePlayer } from "../context/PlayerContext";
import { Button } from "./ui";

interface Props {
  /** Titles to play in order; the first one starts. */
  queue: number[];
  startMs: number;
  title?: string;
  subtitle?: string;
  disabled?: boolean;
}

/** Starts a watch-together group for this title and plays it as its host. */
export default function WatchTogetherButton(props: Props) {
  const player = usePlayer();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");

  const start = async () => {
    if (props.queue.length === 0) return;
    setBusy(true);
    setError("");
    try {
      const result = await client.POST("/api/v1/syncplay/groups", {
        body: { queue: props.queue, startMs: Math.max(0, Math.round(props.startMs)) },
      });
      const membership = result.data;
      if (!membership) {
        setError("Could not start a group. Try again later.");
        return;
      }
      player.playItem({
        itemId: membership.group.itemId,
        initialStartMs: props.startMs,
        title: props.title,
        subtitle: props.subtitle,
        watchGroup: { groupId: membership.group.id, memberId: membership.memberId },
      });
    } catch {
      setError("Could not start a group. Try again later.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Button
        size="md"
        variant="secondary"
        disabled={props.disabled || busy() || props.queue.length === 0}
        onClick={() => void start()}
        title="Others can join from Watch together and watch in step with you."
      >
        <span>{busy() ? "Starting…" : "Watch together"}</span>
      </Button>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
    </>
  );
}
