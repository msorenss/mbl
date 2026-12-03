import { A, useParams } from "@solidjs/router";
import { createResource, createSignal, Show } from "solid-js";
import client from "../api/client";
import { Button } from "../components/ui";

/** Public page for a one-time password reset link from an administrator. */
export default function PasswordReset() {
  const params = useParams();
  const [password, setPassword] = createSignal("");
  const [repeat, setRepeat] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [done, setDone] = createSignal(false);
  const [info] = createResource(
    () => params.code,
    async (code) => {
      const result = await client.GET("/api/v1/auth/password-reset/{code}", {
        params: { path: { code } },
      });
      if (!result.data) throw new Error("This link is unknown, used or expired.");
      return result.data;
    },
  );
  const submit = async (e: Event) => {
    e.preventDefault();
    setError("");
    if (password() !== repeat()) {
      setError("The passwords are not the same.");
      return;
    }
    setBusy(true);
    try {
      const result = await client.POST("/api/v1/auth/password-reset/{code}", {
        params: { path: { code: params.code ?? "" } },
        body: { password: password() },
      });
      if (!result.response.ok) {
        const message = (result.error as { message?: string } | undefined)?.message;
        throw new Error(
          message?.replace(/^[a-z_]+:\s*/, "") || "This link is unknown, used or expired.",
        );
      }
      setDone(true);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not set the password.");
    } finally {
      setBusy(false);
    }
  };
  return (
    <main style={{ "max-width": "420px", margin: "10vh auto", padding: "0 16px" }}>
      <h1 style={{ "font-size": "24px" }}>Choose a new password</h1>
      <Show
        when={!info.error}
        fallback={<p role="alert">This link is unknown, used or expired.</p>}
      >
        <Show when={info()}>
          {(who) => (
            <Show
              when={!done()}
              fallback={
                <p role="status">
                  Your password is set. <A href="/login">Sign in</A>
                </p>
              }
            >
              <p style={{ color: "var(--text-secondary)" }}>
                {`For ${who().displayName} (${who().username}).`}
              </p>
              <form onSubmit={submit} style={{ display: "grid", gap: "10px" }}>
                <label>
                  New password
                  <input
                    type="password"
                    autocomplete="new-password"
                    required
                    minLength={8}
                    value={password()}
                    onInput={(e) => setPassword(e.currentTarget.value)}
                    style={{ width: "100%" }}
                  />
                </label>
                <label>
                  Repeat the new password
                  <input
                    type="password"
                    autocomplete="new-password"
                    required
                    value={repeat()}
                    onInput={(e) => setRepeat(e.currentTarget.value)}
                    style={{ width: "100%" }}
                  />
                </label>
                <div>
                  <Button type="submit" disabled={busy()}>
                    Set password
                  </Button>
                </div>
                <Show when={error()}>
                  <p role="alert" style={{ margin: 0, color: "var(--danger)" }}>
                    {error()}
                  </p>
                </Show>
              </form>
            </Show>
          )}
        </Show>
      </Show>
    </main>
  );
}
