import { useNavigate } from "@solidjs/router";
import { createSignal, type JSX, onMount, Show } from "solid-js";
import client from "../api/client";
import { useAuth } from "../context/AuthContext";

function Frame(props: { title: string; children: JSX.Element }) {
  return (
    <div
      style={{
        display: "flex",
        "justify-content": "center",
        "align-items": "center",
        "min-height": "100dvh",
        padding: "max(20px, env(safe-area-inset-top)) 16px max(20px, env(safe-area-inset-bottom))",
        background: "var(--bg-base)",
      }}
    >
      <main
        class="mbl-page mbl-card-section"
        style={{
          width: "min(480px, 100%)",
          padding: "clamp(24px, 5vw, 34px)",
          display: "grid",
          gap: "12px",
        }}
      >
        <h1 style={{ margin: 0 }}>{props.title}</h1>
        {props.children}
      </main>
    </div>
  );
}

/** `/friends/join?code=…`: a friend link opened in a browser rather than pasted into MBL. */
export function FriendJoin() {
  const link = window.location.href;
  return (
    <Frame title="You are invited as a friend">
      <p style={{ margin: 0 }}>
        Someone shares part of their MBL with you. Open your own MBL server, go to Account &
        security, Servers, Friends' servers, and paste this link there. You then open their server
        from yours, signed in, without a password of its own.
      </p>
      <label style={{ display: "grid", gap: "6px" }}>
        <span style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
          Friend link
        </span>
        <input readonly value={link} onFocus={(e) => e.currentTarget.select()} />
      </label>
      <p style={{ margin: 0, "font-size": "var(--font-size-sm)", color: "var(--text-secondary)" }}>
        No MBL of your own? Ask for an ordinary invitation link instead.
      </p>
    </Frame>
  );
}

/** `/friend-sign-in#<code>`: lands here from a friend's server and signs in once. */
export function FriendSignIn() {
  const navigate = useNavigate();
  const { adoptToken } = useAuth();
  const [error, setError] = createSignal("");
  onMount(async () => {
    const code = window.location.hash.replace(/^#/, "");
    history.replaceState(null, "", window.location.pathname);
    if (!code) {
      setError("This sign-in link is incomplete. Open the server again from your own MBL.");
      return;
    }
    const res = await client
      .POST("/api/v1/friends/redeem", { body: { code } })
      .catch(() => undefined);
    if (!res?.data) {
      setError(
        "This sign-in link has expired or was already used. Open the server again from your own MBL.",
      );
      return;
    }
    await adoptToken(res.data.token);
    navigate("/", { replace: true });
  });
  return (
    <Frame title="Signing in">
      <Show when={error()} fallback={<p role="status">Signing you in as a friend…</p>}>
        <p role="alert">{error()}</p>
      </Show>
    </Frame>
  );
}
