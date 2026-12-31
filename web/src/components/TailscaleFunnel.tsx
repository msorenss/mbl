import { createEffect, createSignal, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button, StatusPill } from "./ui";

type Funnel = components["schemas"]["FunnelStatus"];

const reason = (value: unknown, fallback: string) =>
  (value as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/** Network page: reach MBL from the internet through Tailscale Funnel, without a port forward. */
export default function TailscaleFunnel(props: { step?: string }) {
  const [status, setStatus] = createSignal<Funnel | null>(null);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const load = async () => {
    const res = await client.GET("/api/v1/system/funnel").catch(() => undefined);
    setStatus(res?.data ?? null);
  };
  // What is missing for Funnel changes with how far Tailscale is set up.
  createEffect(() => {
    props.step;
    void load();
  });

  const set = async (enabled: boolean) => {
    if (
      enabled &&
      !window.confirm(
        "Turn on Funnel? MBL's sign-in page becomes reachable by anyone on the internet at its ts.net address. Use strong passwords and two-step sign-in.",
      )
    )
      return;
    setError("");
    setBusy(true);
    const res = await client
      .PUT("/api/v1/system/funnel", { body: { enabled } })
      .catch(() => undefined);
    setBusy(false);
    if (res?.data) setStatus(res.data);
    else setError(reason(res?.error, "Could not change Funnel."));
  };

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
      <div style={{ display: "flex", gap: "10px", "align-items": "center", "flex-wrap": "wrap" }}>
        <h2 style={{ margin: 0 }}>Tailscale Funnel</h2>
        <Show when={status()}>
          {(s) => (
            <StatusPill tone={s().enabled ? "ok" : "neutral"}>
              {s().enabled ? "On" : "Off"}
            </StatusPill>
          )}
        </Show>
      </div>
      <p style={{ margin: 0, "font-size": "var(--font-size-sm)", color: "var(--text-secondary)" }}>
        Reach MBL from the internet at this machine's ts.net address, with a real HTTPS certificate,
        without opening a port on the router. Traffic goes through Tailscale's relays, which limit
        bandwidth, so it suits friends and phones better than 4K films.
      </p>
      <Show when={status()} fallback={<p role="status">Checking Tailscale…</p>}>
        {(s) => (
          <>
            <Show when={s().url}>
              {(url) => (
                <label style={{ display: "grid", gap: "6px" }}>
                  <span style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
                    Internet address
                  </span>
                  <input readonly value={url()} onFocus={(e) => e.currentTarget.select()} />
                  <span style={{ "font-size": "var(--font-size-xs)", color: "var(--text-muted)" }}>
                    A new address can take up to 10 minutes to work everywhere.
                  </span>
                </label>
              )}
            </Show>
            <Show when={s().problem}>
              {(problem) => (
                <p role="status" style={{ margin: 0 }}>
                  {problem()}
                </p>
              )}
            </Show>
            <div style={{ display: "flex", gap: "10px", "flex-wrap": "wrap" }}>
              <Show
                when={s().enabled}
                fallback={
                  <Button disabled={busy() || !s().tailscaleRunning} onClick={() => void set(true)}>
                    Turn on Funnel
                  </Button>
                }
              >
                <Button variant="secondary" disabled={busy()} onClick={() => void set(false)}>
                  Turn off Funnel
                </Button>
              </Show>
              <Button variant="secondary" disabled={busy()} onClick={() => void load()}>
                Check again
              </Button>
            </div>
            <p
              style={{
                margin: 0,
                "font-size": "var(--font-size-xs)",
                color: "var(--text-muted)",
              }}
            >
              Requests through Funnel always count as coming from the internet: administration stays
              closed to them, and the internet upload limit applies.
            </p>
          </>
        )}
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0 }}>
          {error()}
        </p>
      </Show>
    </section>
  );
}
