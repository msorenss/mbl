import { createSignal, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";

/**
 * "Sign in with another device" on the sign-in page: shows a Quick Connect code and its QR
 * code. Scanning it with a phone that is signed in opens the approval page; this page then
 * signs in by itself.
 */
export function QuickConnectSignIn(props: {
  onSignedIn: (token: string) => void;
  onClose: () => void;
}) {
  const [code, setCode] = createSignal("");
  const [qr, setQr] = createSignal("");
  const [error, setError] = createSignal("");
  const [expired, setExpired] = createSignal(false);
  let timer: ReturnType<typeof setInterval> | undefined;
  let qrUrl = "";

  const stop = () => {
    if (timer) clearInterval(timer);
    timer = undefined;
    if (qrUrl) URL.revokeObjectURL(qrUrl);
    qrUrl = "";
  };
  onCleanup(stop);

  const start = async () => {
    stop();
    setError("");
    setExpired(false);
    setQr("");
    setCode("");
    const result = await client
      .POST("/api/v1/auth/quick-connect", {
        body: { deviceName: browserName(), clientName: "mbl-web" },
      })
      .catch(() => undefined);
    if (!result?.data) {
      setError(
        result?.response.status === 503
          ? "Too many devices are waiting. Try again in a few minutes."
          : "Could not start. Check the connection.",
      );
      return;
    }
    const { code: newCode, secret, expiresInSecs } = result.data;
    setCode(newCode);
    try {
      const image = await fetch(`/api/v1/auth/quick-connect/qr?code=${newCode}`);
      if (image.ok) {
        qrUrl = URL.createObjectURL(await image.blob());
        setQr(qrUrl);
      }
    } catch {
      // The code alone still works.
    }
    const deadline = Date.now() + expiresInSecs * 1000;
    timer = setInterval(async () => {
      if (Date.now() > deadline) {
        stop();
        setExpired(true);
        return;
      }
      const poll = await client
        .POST("/api/v1/auth/quick-connect/poll", { body: { secret } })
        .catch(() => undefined);
      if (poll?.response.status === 404) {
        stop();
        setExpired(true);
      } else if (poll?.data?.authorized && poll.data.token) {
        stop();
        props.onSignedIn(poll.data.token);
      }
    }, 2000);
  };
  onMount(() => void start());

  return (
    <div
      data-testid="quick-connect-sign-in"
      style={{ display: "grid", gap: "12px", "justify-items": "center", "text-align": "center" }}
    >
      <p style={{ margin: 0, "font-size": "13px", color: "var(--text-secondary)" }}>
        Scan the code with a phone or tablet that is signed in to MBL, or open Sign in a device
        there and enter the numbers.
      </p>
      <Show when={qr()}>
        <img
          src={qr()}
          alt="QR code for signing in"
          width="200"
          height="200"
          style={{ "border-radius": "var(--radius-sm)", background: "#fff" }}
        />
      </Show>
      <Show when={code()}>
        <output
          aria-label="Sign-in code"
          style={{ "font-size": "28px", "font-weight": "700", "letter-spacing": "0.2em" }}
        >
          {code()}
        </output>
      </Show>
      <Show when={expired()}>
        <p role="status" style={{ margin: 0, "font-size": "13px" }}>
          The code has expired.{" "}
          <button type="button" onClick={() => void start()}>
            New code
          </button>
        </p>
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0, color: "var(--danger-text)", "font-size": "13px" }}>
          {error()}
        </p>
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

function browserName(): string {
  const agent = navigator.userAgent;
  const browser = /Edg\//.test(agent)
    ? "Edge"
    : /Firefox\//.test(agent)
      ? "Firefox"
      : /Chrome\//.test(agent)
        ? "Chrome"
        : /Safari\//.test(agent)
          ? "Safari"
          : "Browser";
  const os = /Windows/.test(agent)
    ? "Windows"
    : /Android/.test(agent)
      ? "Android"
      : /iPhone|iPad/.test(agent)
        ? "iOS"
        : /Mac OS/.test(agent)
          ? "macOS"
          : /Linux/.test(agent)
            ? "Linux"
            : "";
  return os ? `${browser} on ${os}` : browser;
}
