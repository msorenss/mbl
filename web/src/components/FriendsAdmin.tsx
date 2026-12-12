import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button } from "./ui";

type Friend = components["schemas"]["Friend"];

/** Users page: friends from other MBL servers, made from friend links. */
export default function FriendsAdmin() {
  const [friends, setFriends] = createSignal<Friend[]>([]);
  const [error, setError] = createSignal("");

  const load = async () => {
    const res = await client.GET("/api/v1/friends").catch(() => undefined);
    setFriends(res?.data ?? []);
  };
  onMount(load);

  const remove = async (friend: Friend) => {
    if (
      !window.confirm(
        `End the friendship with ${friend.displayName}? Their account here, its history and sessions are removed.`,
      )
    )
      return;
    setError("");
    const res = await client
      .DELETE("/api/v1/friends/{id}", { params: { path: { id: friend.id } } })
      .catch(() => undefined);
    if (res?.response?.status !== 204) setError("Could not end the friendship.");
    await load();
  };

  return (
    <section
      class="mbl-card-section"
      style={{ display: "grid", gap: "12px", "margin-top": "24px" }}
    >
      <h2 style={{ margin: 0 }}>Friends from other servers</h2>
      <p style={{ margin: 0, "font-size": "var(--font-size-sm)", color: "var(--text-secondary)" }}>
        People who joined with a friend link from their own MBL. They sign in through their server;
        change their libraries and age limit like any other user above.
      </p>
      <Show
        when={friends().length > 0}
        fallback={<p style={{ margin: 0, color: "var(--text-muted)" }}>No friends yet.</p>}
      >
        <table class="mbl-table">
          <thead>
            <tr>
              <th>Friend</th>
              <th>Their server</th>
              <th>Last opened</th>
              <th />
            </tr>
          </thead>
          <tbody>
            <For each={friends()}>
              {(friend) => (
                <tr>
                  <td class="mbl-table-title" data-label="Friend">
                    {friend.displayName}
                  </td>
                  <td data-label="Their server">{friend.serverName}</td>
                  <td data-label="Last opened">
                    {friend.lastUsedAt ? new Date(friend.lastUsedAt).toLocaleString() : "Never"}
                  </td>
                  <td class="mbl-table-actions">
                    <Button variant="danger" onClick={() => void remove(friend)}>
                      End friendship
                    </Button>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Show>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
    </section>
  );
}
