import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button } from "./ui";

type FriendServer = components["schemas"]["FriendServer"];

const reason = (value: unknown, fallback: string) =>
  (value as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/** Account: friends' MBL servers you joined with a friend link, opened signed in from here. */
export default function FriendServers() {
  const [servers, setServers] = createSignal<FriendServer[]>([]);
  const [link, setLink] = createSignal("");
  const [name, setName] = createSignal("");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const load = async () => {
    const res = await client.GET("/api/v1/friends/servers").catch(() => undefined);
    setServers(res?.data ?? []);
  };
  onMount(load);

  const add = async (event: Event) => {
    event.preventDefault();
    setError("");
    setBusy(true);
    try {
      const res = await client.POST("/api/v1/friends/servers", {
        body: { link: link().trim(), name: name().trim() || undefined },
      });
      if (!res.data) {
        setError(reason(res.error, "Could not join that server."));
        return;
      }
      setLink("");
      setName("");
      await load();
    } catch {
      setError("Could not reach this server.");
    } finally {
      setBusy(false);
    }
  };

  const open = async (server: FriendServer) => {
    setError("");
    // Open the window first: a window opened after waiting for an answer is often blocked.
    const target = window.open("about:blank", "_blank");
    const res = await client
      .POST("/api/v1/friends/servers/{id}/open", { params: { path: { id: server.id } } })
      .catch(() => undefined);
    if (!res?.data) {
      target?.close();
      setError(reason(res?.error, `Could not open ${server.name}.`));
      return;
    }
    if (target) target.location.href = res.data.url;
    else window.location.href = res.data.url;
  };

  const remove = async (server: FriendServer) => {
    if (!window.confirm(`Leave ${server.name}? You need a new friend link to come back.`)) return;
    setError("");
    const res = await client
      .DELETE("/api/v1/friends/servers/{id}", { params: { path: { id: server.id } } })
      .catch(() => undefined);
    if (res?.response?.status !== 204) setError("Could not leave the server.");
    await load();
  };

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
      <h2 style={{ margin: 0 }}>Friends' servers</h2>
      <p style={{ margin: 0, "font-size": "var(--font-size-sm)", color: "var(--text-secondary)" }}>
        Someone with their own MBL can share part of it with you. Paste the friend link they sent;
        you then open their server from here, signed in, without a password there.
      </p>
      <Show when={servers().length > 0}>
        <ul class="mbl-stack" style={{ margin: 0, padding: 0, "list-style": "none" }}>
          <For each={servers()}>
            {(server) => (
              <li
                style={{
                  display: "flex",
                  gap: "10px",
                  "align-items": "center",
                  "flex-wrap": "wrap",
                }}
              >
                <span style={{ flex: "1 1 160px", "min-width": 0 }}>
                  <strong>{server.name}</strong>
                  <br />
                  <span style={{ "font-size": "var(--font-size-xs)", color: "var(--text-muted)" }}>
                    {server.url}
                  </span>
                </span>
                <Button onClick={() => void open(server)}>Open</Button>
                <Button variant="secondary" onClick={() => void remove(server)}>
                  Leave
                </Button>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <form onSubmit={add} style={{ display: "grid", gap: "8px" }}>
        <label style={{ display: "grid", gap: "6px" }}>
          <span style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
            Friend link
          </span>
          <input
            required
            placeholder="https://their.server/friends/join?code=…"
            value={link()}
            onInput={(e) => setLink(e.currentTarget.value)}
          />
        </label>
        <label style={{ display: "grid", gap: "6px" }}>
          <span style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
            Name (optional)
          </span>
          <input value={name()} onInput={(e) => setName(e.currentTarget.value)} />
        </label>
        <div>
          <Button type="submit" disabled={busy() || !link().trim()}>
            {busy() ? "Joining…" : "Join server"}
          </Button>
        </div>
      </form>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0 }}>
          {error()}
        </p>
      </Show>
    </section>
  );
}
