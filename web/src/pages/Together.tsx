import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import { Button, EmptyState, PageHeader, StatusPill } from "../components/ui";
import { usePlayer } from "../context/PlayerContext";
import { groupPositionMs, type WatchGroupSummary } from "../utils/syncPlay";
import { formatClock } from "../utils/time";
import { createTimedSignal } from "../utils/timedSignal";

/** Open watch-together groups one may join. */
export default function Together() {
  const player = usePlayer();
  const [groups, setGroups] = createSignal<WatchGroupSummary[]>([]);
  const [loaded, setLoaded] = createSignal(false);
  const [joining, setJoining] = createSignal<string | null>(null);
  const [error, setError] = createTimedSignal<string>("", 10000);

  const refresh = async () => {
    try {
      const result = await client.GET("/api/v1/syncplay/groups", {});
      if (result.data) {
        setGroups(result.data);
        setError("");
      } else setError("Could not load the groups.");
    } catch {
      setError("Could not load the groups.");
    } finally {
      setLoaded(true);
    }
  };

  onMount(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), 5000);
    onCleanup(() => window.clearInterval(timer));
  });

  const join = async (group: WatchGroupSummary) => {
    setJoining(group.id);
    try {
      const result = await client.POST("/api/v1/syncplay/groups/{id}/join", {
        params: { path: { id: group.id } },
      });
      const membership = result.data;
      if (!membership) {
        setError(
          result.response.status === 409
            ? "The group is full."
            : "The group is gone or you cannot watch its title.",
        );
        void refresh();
        return;
      }
      const g = membership.group;
      player.playItem({
        itemId: g.itemId,
        title: g.itemTitle,
        initialStartMs: groupPositionMs(g, Date.now()),
        watchGroup: { groupId: g.id, memberId: membership.memberId },
      });
    } catch {
      setError("Could not join the group.");
    } finally {
      setJoining(null);
    }
  };

  const stateLabel = (g: WatchGroupSummary) =>
    g.state === "playing" ? "Playing" : g.state === "paused" ? "Paused" : "Starting";

  return (
    <div class="mbl-stack">
      <PageHeader
        title="Watch together"
        intro="Watch the same title in step with others, each on their own screen. Start a group from a title's page with Watch together."
      />
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
      <Show
        when={groups().length > 0}
        fallback={
          <EmptyState
            loading={!loaded()}
            title={loaded() ? "No groups right now" : "Loading groups…"}
            text="When someone starts watching together, the group shows up here."
          />
        }
      >
        <ul class="mbl-card-grid mbl-plain-list" aria-label="Groups">
          <For each={groups()}>
            {(g) => (
              <li class="mbl-card-section">
                <h2 class="mbl-section-title">{g.name}</h2>
                <p>{g.itemTitle}</p>
                <p class="mbl-together-meta">
                  {g.hostName} · {g.members} {g.members === 1 ? "person" : "people"} ·{" "}
                  {formatClock(g.positionMs)}
                </p>
                <div class="mbl-card-foot">
                  <StatusPill tone={g.state === "playing" ? "ok" : "neutral"}>
                    {stateLabel(g)}
                  </StatusPill>
                  <Button
                    onClick={() => void join(g)}
                    disabled={joining() !== null}
                    aria-label={`Join ${g.name}`}
                  >
                    {joining() === g.id ? "Joining…" : "Join"}
                  </Button>
                </div>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}
