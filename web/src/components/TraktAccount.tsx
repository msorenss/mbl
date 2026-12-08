import { createResource, createSignal, onCleanup, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Badge, Button } from "./ui";

type Status = components["schemas"]["TraktStatus"];

const reason = (value: unknown, fallback: string) =>
  (value as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/** Account: connect your Trakt account so your own ratings sync both ways. */
export default function TraktAccount() {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  const [status, { mutate, refetch }] = createResource(async () => {
    const result = await client.GET("/api/v1/users/me/trakt");
    return (result.data ?? null) as Status | null;
  });
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));

  const poll = (interval: number) => {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const result = await client.POST("/api/v1/users/me/trakt/poll");
      if (!result.data) {
        setError(reason(result.error, "The sign-in did not finish; connect again."));
        await refetch();
        return;
      }
      mutate(result.data);
      if (result.data.connected) setNotice("Connected. Your ratings sync every hour.");
      else if (result.data.pending) poll(result.data.pending.interval);
    }, interval * 1000);
  };

  const connect = async () => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const result = await client.POST("/api/v1/users/me/trakt/connect");
      if (!result.data) throw new Error(reason(result.error, "Could not start the Trakt sign-in."));
      const current = status();
      if (current) mutate({ ...current, pending: result.data });
      poll(result.data.interval);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not start the Trakt sign-in.");
    } finally {
      setBusy(false);
    }
  };

  const sync = async () => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const result = await client.POST("/api/v1/users/me/trakt/sync");
      if (!result.data) throw new Error(reason(result.error, "Could not sync with Trakt."));
      const r = result.data;
      setNotice(
        status()?.syncHistory
          ? `Synced: ${r.received} from Trakt, ${r.sent} to Trakt, ${r.removed} removed. History: ${r.watchedReceived ?? 0} watched here, ${r.watchedSent ?? 0} to Trakt, ${r.unwatchedHere ?? 0} unwatched here, ${r.unwatchedThere ?? 0} unwatched on Trakt, ${r.progressReceived ?? 0} places to resume.`
          : `Synced: ${r.received} from Trakt, ${r.sent} to Trakt, ${r.removed} removed.`,
      );
      await refetch();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not sync with Trakt.");
    } finally {
      setBusy(false);
    }
  };

  const setOption = async (option: { syncHistory?: boolean; scrobble?: boolean }) => {
    setError("");
    const result = await client.PUT("/api/v1/users/me/trakt", { body: option });
    if (result.data) mutate(result.data);
    else setError(reason(result.error, "Could not save the Trakt choice."));
  };

  const disconnect = async () => {
    if (!confirm("Disconnect your Trakt account? Your ratings stay in MBL.")) return;
    setBusy(true);
    await client.DELETE("/api/v1/users/me/trakt");
    setBusy(false);
    setNotice("");
    await refetch();
  };

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
      <h2 style={{ margin: 0, "font-size": "18px" }}>
        Trakt <Show when={status()?.connected}>{<Badge>Connected</Badge>}</Show>
      </h2>
      <Show when={status()}>
        {(s) => (
          <Show
            when={s().available}
            fallback={
              <p style={{ margin: 0, color: "var(--text-secondary)" }}>
                An administrator sets up Trakt under Server settings before accounts can be
                connected.
              </p>
            }
          >
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              Connect your Trakt account and your own ratings sync both ways every hour. The newer
              rating wins, and a rating you remove here is removed on Trakt too.
            </p>
            <Show
              when={s().connected}
              fallback={
                <Show
                  when={s().pending}
                  fallback={
                    <div>
                      <Button onClick={() => void connect()} disabled={busy()}>
                        Connect Trakt
                      </Button>
                    </div>
                  }
                >
                  {(pending) => (
                    <div style={{ display: "grid", gap: "6px" }}>
                      <span>Open the link and enter this code:</span>
                      <code style={{ "font-size": "22px", "letter-spacing": "2px" }}>
                        {pending().userCode}
                      </code>
                      <a
                        href={`${pending().verificationUrl}/${pending().userCode}`}
                        target="_blank"
                        rel="noopener noreferrer"
                      >
                        {pending().verificationUrl} ↗
                      </a>
                      <span style={{ "font-size": "12px", color: "var(--text-secondary)" }}>
                        Waiting for Trakt…
                      </span>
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
              <label style={{ display: "flex", gap: "8px", "align-items": "flex-start" }}>
                <input
                  type="checkbox"
                  checked={s().syncHistory}
                  onChange={(e) => void setOption({ syncHistory: e.currentTarget.checked })}
                />
                <span>
                  Also sync watch history
                  <span
                    style={{
                      display: "block",
                      "font-size": "12px",
                      color: "var(--text-secondary)",
                    }}
                  >
                    Watched films and episodes and where you stopped sync both ways.
                  </span>
                </span>
              </label>
              <label style={{ display: "flex", gap: "8px", "align-items": "flex-start" }}>
                <input
                  type="checkbox"
                  checked={s().scrobble}
                  onChange={(e) => void setOption({ scrobble: e.currentTarget.checked })}
                />
                <span>
                  Scrobble while playing
                  <span
                    style={{
                      display: "block",
                      "font-size": "12px",
                      color: "var(--text-secondary)",
                    }}
                  >
                    Trakt shows what you are watching and records it when you finish.
                  </span>
                </span>
              </label>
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
