import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { castManager } from "../utils/cast";
import { castFromLinkedServer } from "../utils/linkedCast";
import { Button, HubRow } from "./ui";

type Group = components["schemas"]["LinkedContinueWatching"];
type Item = components["schemas"]["LinkedResumeItem"];

/** "S2 · E1" for episodes, the year for films. */
export function resumeSubtitle(item: Item): string {
  if (item.kind === "episode" && item.idx != null && item.parentIdx != null)
    return `S${item.parentIdx} · E${item.idx}`;
  return item.year ? String(item.year) : "";
}

/**
 * "Continue watching" on each linked MBL server (M5). The titles play on that server, so a card
 * opens its page there, where you are signed in with that server's account.
 */
export default function LinkedContinueWatching() {
  const [groups, setGroups] = createSignal<Group[]>([]);
  const [canCast, setCanCast] = createSignal(castManager.getState().isAvailable);
  const [castError, setCastError] = createSignal("");
  onCleanup(castManager.subscribe((s) => setCanCast(s.isAvailable)));
  const cast = async (group: Group, item: Item) => {
    setCastError("");
    try {
      await castFromLinkedServer(group.serverId, item.id, item.viewOffsetMs ?? 0);
    } catch (e) {
      setCastError(e instanceof Error ? e.message : "Casting did not start.");
    }
  };
  onMount(async () => {
    const res = await client.GET("/api/v1/linked-servers/continue-watching").catch(() => undefined);
    setGroups(((res?.data as Group[] | undefined) ?? []).filter((g) => g.items.length > 0));
  });
  return (
    <For each={groups()}>
      {(group) => (
        <HubRow
          title={`Continue watching on ${group.serverName}`}
          linkHref={group.url}
          linkLabel={`Open ${group.serverName}`}
        >
          <For each={group.items}>
            {(item) => {
              const share = () =>
                item.durationMs && item.viewOffsetMs
                  ? Math.min(100, Math.round((100 * item.viewOffsetMs) / item.durationMs))
                  : 0;
              return (
                <div style={{ flex: "0 0 240px", display: "grid", gap: "6px" }}>
                  <a
                    class="mbl-linked-resume"
                    href={`${group.url}/item/${item.id}`}
                    target="_blank"
                    rel="noopener"
                    data-item={item.id}
                    style={{
                      display: "flex",
                      "flex-direction": "column",
                      "justify-content": "space-between",
                      gap: "8px",
                      padding: "14px",
                      "min-height": "110px",
                      "border-radius": "var(--radius-md)",
                      background: "var(--bg-surface)",
                      border: "1px solid var(--border)",
                      color: "var(--text-primary)",
                      "text-decoration": "none",
                    }}
                  >
                    <div>
                      <div style={{ "font-weight": "650" }}>{item.title}</div>
                      <div style={{ "font-size": "13px", color: "var(--text-secondary)" }}>
                        {resumeSubtitle(item)}
                      </div>
                    </div>
                    <Show when={share() > 0}>
                      <div
                        role="progressbar"
                        aria-valuenow={share()}
                        aria-valuemin={0}
                        aria-valuemax={100}
                        style={{
                          height: "4px",
                          background: "var(--border)",
                          "border-radius": "2px",
                          overflow: "hidden",
                        }}
                      >
                        <div
                          style={{
                            width: `${share()}%`,
                            height: "100%",
                            background: "var(--accent)",
                          }}
                        />
                      </div>
                    </Show>
                  </a>
                  <Show when={canCast()}>
                    <Button size="sm" variant="secondary" onClick={() => void cast(group, item)}>
                      Cast
                    </Button>
                  </Show>
                </div>
              );
            }}
          </For>
          <Show when={castError()}>
            <p role="alert" style={{ color: "var(--danger-text)", margin: 0 }}>
              {castError()}
            </p>
          </Show>
        </HubRow>
      )}
    </For>
  );
}
