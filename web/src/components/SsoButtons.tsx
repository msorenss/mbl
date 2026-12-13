import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { ssoErrorText, startSso } from "../utils/sso";
import { Button } from "./ui";

/**
 * "Sign in with …" buttons on the login page, when an administrator set up providers. With an
 * `invite` they read "Join with …" and make the account from that invitation.
 */
export default function SsoButtons(props: { next: string; invite?: string }) {
  const [providers] = createResource(async () => {
    const res = await client.GET("/api/v1/auth/oidc/providers").catch(() => undefined);
    return Array.isArray(res?.data) ? res.data : [];
  });
  const fromAddress = ssoErrorText(new URLSearchParams(window.location.search).get("sso_error"));
  const [error, setError] = createSignal(fromAddress);
  const [busy, setBusy] = createSignal("");

  const go = async (id: string) => {
    setBusy(id);
    setError(null);
    const problem = await startSso(id, { next: props.next, invite: props.invite });
    if (problem) {
      setError(problem);
      setBusy("");
    }
  };

  return (
    <Show when={(providers() ?? []).length > 0 || error()}>
      <div style={{ display: "grid", gap: "10px", "margin-top": "18px" }}>
        <Show when={(providers() ?? []).length > 0}>
          <div
            aria-hidden="true"
            style={{
              display: "flex",
              "align-items": "center",
              gap: "10px",
              color: "var(--text-muted)",
              "font-size": "var(--font-size-xs)",
            }}
          >
            <span style={{ flex: 1, height: "1px", background: "var(--border-subtle)" }} />
            or
            <span style={{ flex: 1, height: "1px", background: "var(--border-subtle)" }} />
          </div>
        </Show>
        <For each={providers()}>
          {(p) => (
            <Button variant="secondary" disabled={busy() !== ""} onClick={() => void go(p.id)}>
              {busy() === p.id
                ? "Opening…"
                : props.invite
                  ? `Join with ${p.name}`
                  : `Sign in with ${p.name}`}
            </Button>
          )}
        </For>
        <Show when={error()}>
          <p role="alert" style={{ margin: 0 }}>
            {error()}
          </p>
        </Show>
      </div>
    </Show>
  );
}
