import { createResource, createSignal, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Badge, Button } from "./ui";

type Status = components["schemas"]["MdbListAccountStatus"];

const reason = (value: unknown, fallback: string) =>
  (value as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/** Account: send your ratings and watch history to your own MDBList account. */
export default function MdbListAccount() {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  const [key, setKey] = createSignal("");
  const [status, { mutate, refetch }] = createResource(async () => {
    const result = await client.GET("/api/v1/users/me/mdblist");
    return (result.data ?? null) as Status | null;
  });

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      await work();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Something went wrong.");
    } finally {
      setBusy(false);
    }
  };

  const save = (body: { apiKey?: string; syncHistory?: boolean; scrobble?: boolean }) =>
    run(async () => {
      const result = await client.PUT("/api/v1/users/me/mdblist", { body });
      if (!result.data) throw new Error(reason(result.error, "Could not save MDBList."));
      mutate(result.data);
      if (body.apiKey) {
        setKey("");
        setNotice("Connected. Your ratings and history are sent every hour.");
      }
    });

  const sync = () =>
    run(async () => {
      const result = await client.POST("/api/v1/users/me/mdblist/sync");
      if (!result.data) throw new Error(reason(result.error, "Could not send to MDBList."));
      const r = result.data;
      setNotice(
        `Sent: ${r.ratingsSent} ratings, ${r.ratingsRemoved} removed, ${r.watchedSent} watched, ${r.unwatchedSent} unwatched.`,
      );
      await refetch();
    });

  const disconnect = () =>
    run(async () => {
      if (!confirm("Disconnect MDBList? Nothing is removed there.")) return;
      await client.DELETE("/api/v1/users/me/mdblist");
      await refetch();
    });

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
      <h2 style={{ margin: 0, "font-size": "18px" }}>
        MDBList <Show when={status()?.connected}>{<Badge>Connected</Badge>}</Show>
      </h2>
      <p style={{ margin: 0, color: "var(--text-secondary)" }}>
        Send your own ratings and watched films and episodes to your MDBList account every hour, and
        scrobble while you watch. MBL only sends; nothing is read back.
      </p>
      <Show when={status()}>
        {(s) => (
          <Show
            when={s().connected}
            fallback={
              <form
                style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}
                onSubmit={(e) => {
                  e.preventDefault();
                  if (key().trim()) void save({ apiKey: key().trim() });
                }}
              >
                <input
                  type="password"
                  autocomplete="off"
                  placeholder="MDBList API key"
                  aria-label="MDBList API key"
                  value={key()}
                  onInput={(e) => setKey(e.currentTarget.value)}
                />
                <Button type="submit" disabled={busy() || !key().trim()}>
                  Connect MDBList
                </Button>
              </form>
            }
          >
            <p style={{ margin: 0 }}>
              {s().username ? `Signed in as ${s().username}.` : "Connected."}{" "}
              {s().lastSyncAt
                ? `Last synced ${new Date(s().lastSyncAt ?? 0).toLocaleString()}.`
                : ""}
            </p>
            <label style={{ display: "flex", gap: "8px" }}>
              <input
                type="checkbox"
                checked={s().syncHistory}
                onChange={(e) => void save({ syncHistory: e.currentTarget.checked })}
              />
              Also send watch history
            </label>
            <label style={{ display: "flex", gap: "8px" }}>
              <input
                type="checkbox"
                checked={s().scrobble}
                onChange={(e) => void save({ scrobble: e.currentTarget.checked })}
              />
              Scrobble while playing
            </label>
            <Show when={s().lastError}>
              <p style={{ margin: 0, color: "var(--danger)" }}>{s().lastError}</p>
            </Show>
            <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
              <Button onClick={() => void sync()} disabled={busy()}>
                Send now
              </Button>
              <Button variant="secondary" onClick={() => void disconnect()} disabled={busy()}>
                Disconnect
              </Button>
            </div>
          </Show>
        )}
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0, color: "var(--danger)" }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ margin: 0, color: "var(--success)" }}>
          {notice()}
        </p>
      </Show>
    </section>
  );
}
