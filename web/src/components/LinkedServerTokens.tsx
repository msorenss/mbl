import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Badge, Button } from "./ui";

type Mine = components["schemas"]["MyLinkedServer"];

const reason = (value: unknown, fallback: string) =>
  (value as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/**
 * Account: your own token on each linked server, so Home shows what you started there. Hidden
 * when no linked server is yours to use.
 */
export default function LinkedServerTokens() {
  const [servers, setServers] = createSignal<Mine[]>([]);
  const [drafts, setDrafts] = createSignal<Record<string, string>>({});
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [made, setMade] = createSignal("");

  const make = async () => {
    setError("");
    const res = await client
      .POST("/api/v1/auth/tokens", {
        body: { name: "Linked MBL server", scopes: ["read", "playback"] },
      })
      .catch(() => undefined);
    if (res?.data) setMade(res.data.token);
    else setError("Could not make a token.");
  };

  const load = async () => {
    const res = await client.GET("/api/v1/linked-servers/mine").catch(() => undefined);
    setServers((res?.data as Mine[] | undefined) ?? []);
  };
  onMount(load);

  const save = async (s: Mine) => {
    setBusy(true);
    setError("");
    try {
      const res = await client.PUT("/api/v1/linked-servers/{id}/my-token", {
        params: { path: { id: s.id } },
        body: { token: drafts()[s.id] ?? "" },
      });
      if (!res.response.ok) throw new Error(reason(res.error, "The token was not accepted."));
      setDrafts({ ...drafts(), [s.id]: "" });
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : "The token was not accepted.");
    } finally {
      setBusy(false);
    }
  };

  const forget = async (s: Mine) => {
    setBusy(true);
    setError("");
    await client
      .DELETE("/api/v1/linked-servers/{id}/my-token", { params: { path: { id: s.id } } })
      .catch(() => undefined);
    await load();
    setBusy(false);
  };

  return (
    <section
      class="mbl-card-section"
      style={{ display: "grid", gap: "12px" }}
      data-testid="linked-tokens"
    >
      <h2 style={{ margin: 0, "font-size": "18px" }}>Linked MBL servers</h2>
      <p style={{ margin: 0, color: "var(--text-secondary)" }}>
        Home can show what you started on another MBL server. On that server, press Make a token
        here, then paste the token on this server under your account there.
      </p>
      <div style={{ display: "flex", gap: "8px", "align-items": "center", "flex-wrap": "wrap" }}>
        <Button size="sm" variant="secondary" onClick={() => void make()}>
          Make a token
        </Button>
        <Show when={made()}>
          <code
            data-testid="made-token"
            style={{ "user-select": "all", "font-size": "13px", "word-break": "break-all" }}
          >
            {made()}
          </code>
        </Show>
      </div>
      <Show when={made()}>
        <p style={{ margin: 0, "font-size": "13px", color: "var(--text-muted)" }}>
          Copy it now; it is not shown again. It can read and start playback, nothing else.
        </p>
      </Show>
      <Show when={servers().length > 0}>
        <For each={servers()}>
          {(s) => (
            <div style={{ display: "grid", gap: "6px" }} data-server={s.id}>
              <div>
                <strong>{s.name}</strong>{" "}
                <span style={{ "font-size": "13px", color: "var(--text-muted)" }}>{s.url}</span>{" "}
                <Show when={s.hasOwnToken}>
                  <Badge>Connected</Badge>
                </Show>
              </div>
              <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
                <input
                  type="password"
                  autocomplete="off"
                  aria-label={`Token on ${s.name}`}
                  placeholder="mbl_…"
                  value={drafts()[s.id] ?? ""}
                  onInput={(e) => setDrafts({ ...drafts(), [s.id]: e.currentTarget.value })}
                  style={{ flex: 1, "min-width": "200px" }}
                />
                <Button
                  size="sm"
                  disabled={busy() || !(drafts()[s.id] ?? "").trim()}
                  onClick={() => void save(s)}
                >
                  Save
                </Button>
                <Show when={s.hasOwnToken}>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={busy()}
                    onClick={() => void forget(s)}
                  >
                    Remove
                  </Button>
                </Show>
              </div>
            </div>
          )}
        </For>
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger)", margin: 0 }}>
          {error()}
        </p>
      </Show>
    </section>
  );
}
