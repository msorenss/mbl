import { createSignal, Show } from "solid-js";
import client from "../api/client";

/** "Forgot password?" on the sign-in page: asks the server to email a reset link. */
export function ForgotPassword(props: { initialLogin?: string; onClose: () => void }) {
  const [login, setLogin] = createSignal(props.initialLogin ?? "");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [sent, setSent] = createSignal(false);

  const submit = async (e: Event) => {
    e.preventDefault();
    if (!login().trim()) return;
    setBusy(true);
    setError("");
    try {
      const result = await client.POST("/api/v1/auth/forgot-password", {
        body: { login: login().trim() },
      });
      if (result.response.status === 503) {
        setError("This server cannot send email. Ask an administrator to reset your password.");
      } else if (!result.response.ok) {
        setError("Enter your username or email address.");
      } else {
        setSent(true);
      }
    } catch {
      setError("Could not reach the server.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      data-testid="forgot-password"
      style={{ display: "flex", "flex-direction": "column", gap: "12px" }}
    >
      <Show
        when={!sent()}
        fallback={
          <p role="status" style={{ margin: 0, "font-size": "13px" }}>
            If an account with a confirmed email address matches, a link to choose a new password is
            on its way. It works once, for an hour.
          </p>
        }
      >
        <form
          onSubmit={submit}
          style={{ display: "flex", "flex-direction": "column", gap: "10px" }}
        >
          <label for="forgot-login" style={{ "font-size": "13px", "font-weight": "600" }}>
            Username or email address
          </label>
          <input
            id="forgot-login"
            type="text"
            autocomplete="username"
            value={login()}
            onInput={(e) => setLogin(e.currentTarget.value)}
          />
          <Show when={error()}>
            <p role="alert" style={{ margin: 0, color: "var(--danger-text)", "font-size": "13px" }}>
              {error()}
            </p>
          </Show>
          <button type="submit" disabled={busy()}>
            Email me a reset link
          </button>
        </form>
      </Show>
      <button
        type="button"
        onClick={() => props.onClose()}
        style={{
          background: "none",
          border: "none",
          color: "var(--accent-text)",
          cursor: "pointer",
          "font-size": "13px",
        }}
      >
        Back to sign in
      </button>
    </div>
  );
}
