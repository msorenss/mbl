import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { ssoErrorText, startSso } from "../utils/sso";
import { formatRelativeTime } from "../utils/time";
import { Button } from "./ui";

/** Account → Sign-in & security: provider accounts linked to this MBL account. */
export default function SsoAccount() {
  const [providers] = createResource(async () => {
    const res = await client.GET("/api/v1/auth/oidc/providers").catch(() => undefined);
    return res?.data ?? [];
  });
  const [linked, { refetch }] = createResource(async () => {
    const res = await client.GET("/api/v1/users/me/oidc").catch(() => undefined);
    return res?.data ?? [];
  });
  const query = new URLSearchParams(window.location.search);
  const [notice, setNotice] = createSignal(
    query.get("sso") === "linked" ? "Linked. You can now sign in with it." : "",
  );
  const [error, setError] = createSignal(ssoErrorText(query.get("sso_error")));

  const link = async (id: string) => {
    setError(null);
    const problem = await startSso(id, { link: true, next: "/account?section=security" });
    if (problem) setError(problem);
  };
  const unlink = async (id: number, name: string) => {
    if (!window.confirm(`Unlink ${name}? You can no longer sign in to MBL with it.`)) return;
    await client.DELETE("/api/v1/users/me/oidc/{id}", { params: { path: { id } } }).catch(() => {});
    setNotice("");
    void refetch();
  };

  return (
    <Show when={(providers() ?? []).length > 0 || (linked() ?? []).length > 0}>
      <section class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
        <h2 style={{ margin: 0 }}>Single sign-on</h2>
        <p
          style={{ margin: 0, "font-size": "var(--font-size-sm)", color: "var(--text-secondary)" }}
        >
          Sign in to MBL with an account you already have elsewhere. Your password here keeps
          working.
        </p>
        <For each={linked()}>
          {(item) => (
            <div
              style={{ display: "flex", gap: "10px", "align-items": "center", "flex-wrap": "wrap" }}
            >
              <span style={{ flex: "1 1 200px" }}>
                <strong>{item.providerName}</strong>
                <Show when={item.email}> · {item.email}</Show>
                <Show when={item.lastLoginAt}>
                  {(at) => (
                    <span style={{ color: "var(--text-muted)" }}>
                      {" "}
                      · last used {formatRelativeTime(at())}
                    </span>
                  )}
                </Show>
              </span>
              <Button variant="secondary" onClick={() => void unlink(item.id, item.providerName)}>
                Unlink
              </Button>
            </div>
          )}
        </For>
        <div style={{ display: "flex", gap: "10px", "flex-wrap": "wrap" }}>
          <For
            each={(providers() ?? []).filter(
              (p) => !(linked() ?? []).some((l) => l.provider === p.id),
            )}
          >
            {(p) => <Button onClick={() => void link(p.id)}>{`Link ${p.name}`}</Button>}
          </For>
        </div>
        <Show when={notice()}>
          <p role="status" style={{ margin: 0 }}>
            {notice()}
          </p>
        </Show>
        <Show when={error()}>
          <p role="alert" style={{ margin: 0 }}>
            {error()}
          </p>
        </Show>
      </section>
    </Show>
  );
}
