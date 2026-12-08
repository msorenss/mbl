import { createResource, createSignal, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Badge, Button } from "./ui";

type Status = components["schemas"]["TmdbAccountStatus"];

const reason = (value: unknown, fallback: string) =>
  (value as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/** Account: connect your TMDB account so your own ratings sync both ways. */
export default function TmdbAccount() {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  const [status, { mutate, refetch }] = createResource(async () => {
    const result = await client.GET("/api/v1/users/me/tmdb");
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

  const connect = () =>
    run(async () => {
      const result = await client.POST("/api/v1/users/me/tmdb/connect");
      if (!result.data) throw new Error(reason(result.error, "Could not start the TMDB sign-in."));
      mutate(result.data);
      if (result.data.approveUrl) window.open(result.data.approveUrl, "_blank", "noopener");
    });

  const finish = () =>
    run(async () => {
      const result = await client.POST("/api/v1/users/me/tmdb/finish");
      if (!result.data) throw new Error(reason(result.error, "TMDB has not approved MBL yet."));
      mutate(result.data);
      setNotice("Connected. Your ratings sync every hour.");
    });

  const sync = () =>
    run(async () => {
      const result = await client.POST("/api/v1/users/me/tmdb/sync");
      if (!result.data) throw new Error(reason(result.error, "Could not sync with TMDB."));
      const r = result.data;
      setNotice(`Synced: ${r.received} from TMDB, ${r.sent} to TMDB, ${r.removed} removed.`);
      await refetch();
    });

  const disconnect = () =>
    run(async () => {
      if (!confirm("Disconnect your TMDB account? Your ratings stay in MBL.")) return;
      await client.DELETE("/api/v1/users/me/tmdb");
      await refetch();
    });

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
      <h2 style={{ margin: 0, "font-size": "18px" }}>
        TMDB <Show when={status()?.connected}>{<Badge>Connected</Badge>}</Show>
      </h2>
      <Show when={status()}>
        {(s) => (
          <Show
            when={s().available}
            fallback={
              <p style={{ margin: 0, color: "var(--text-secondary)" }}>
                An administrator adds a TMDB API key under Server settings before accounts can be
                connected.
              </p>
            }
          >
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              Connect your TMDB account and your own ratings of films, shows and episodes sync both
              ways every hour. A rating changed or removed on one side changes on the other.
            </p>
            <Show
              when={s().connected}
              fallback={
                <Show
                  when={s().approveUrl}
                  fallback={
                    <div>
                      <Button onClick={() => void connect()} disabled={busy()}>
                        Connect TMDB
                      </Button>
                    </div>
                  }
                >
                  {(url) => (
                    <div style={{ display: "grid", gap: "8px" }}>
                      <span>Approve MBL on themoviedb.org, then come back and finish.</span>
                      <a href={url()} target="_blank" rel="noopener noreferrer">
                        themoviedb.org ↗
                      </a>
                      <div>
                        <Button onClick={() => void finish()} disabled={busy()}>
                          I approved it
                        </Button>
                      </div>
                    </div>
                  )}
                </Show>
              }
            >
              <p style={{ margin: 0 }}>
                {s().username ? `Signed in as ${s().username}.` : "Connected."}{" "}
                {s().lastSyncAt
                  ? `Last synced ${new Date(s().lastSyncAt ?? 0).toLocaleString()}.`
                  : ""}
              </p>
              <Show when={s().lastError}>
                <p style={{ margin: 0, color: "var(--danger)" }}>{s().lastError}</p>
              </Show>
              <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
                <Button onClick={() => void sync()} disabled={busy()}>
                  Sync now
                </Button>
                <Button variant="secondary" onClick={() => void disconnect()} disabled={busy()}>
                  Disconnect
                </Button>
              </div>
            </Show>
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
