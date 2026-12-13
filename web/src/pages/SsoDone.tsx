import { useNavigate } from "@solidjs/router";
import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { useAuth } from "../context/AuthContext";

/** `/sso#code=…&next=…`: the provider sent the browser back; trade the code for a session. */
export default function SsoDone() {
  const navigate = useNavigate();
  const { adoptToken } = useAuth();
  const [error, setError] = createSignal("");
  onMount(async () => {
    const params = new URLSearchParams(window.location.hash.replace(/^#/, ""));
    history.replaceState(null, "", window.location.pathname);
    const code = params.get("code") ?? "";
    const raw = params.get("next") ?? "/";
    const next = raw.startsWith("/") && !raw.startsWith("//") ? raw : "/";
    if (!code) {
      setError("This sign-in is incomplete. Start again from the sign-in page.");
      return;
    }
    const res = await client
      .POST("/api/v1/auth/oidc/redeem", { body: { code } })
      .catch(() => undefined);
    if (!res?.data) {
      setError("This sign-in has expired or was already used. Start again from the sign-in page.");
      return;
    }
    await adoptToken(res.data.token);
    navigate(next, { replace: true });
  });
  return (
    <div
      style={{
        display: "flex",
        "justify-content": "center",
        "align-items": "center",
        "min-height": "100dvh",
        padding: "20px 16px",
        background: "var(--bg-base)",
      }}
    >
      <main
        class="mbl-page mbl-card-section"
        style={{ width: "min(480px, 100%)", padding: "28px", display: "grid", gap: "12px" }}
      >
        <h1 style={{ margin: 0 }}>Signing in</h1>
        <Show when={error()} fallback={<p role="status">Signing you in…</p>}>
          <p role="alert">{error()}</p>
          <a href="/login">Back to sign-in</a>
        </Show>
      </main>
    </div>
  );
}
