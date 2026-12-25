import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { Badge, Button } from "./ui";

type Security = "starttls" | "tls" | "none";

const errorText = (error: unknown, fallback: string) =>
  (error as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/** Server settings: the mail server MBL sends password resets and sign-in codes through. */
export default function EmailSettings() {
  const [host, setHost] = createSignal("");
  const [port, setPort] = createSignal("");
  const [security, setSecurity] = createSignal<Security>("starttls");
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [hasPassword, setHasPassword] = createSignal(false);
  const [from, setFrom] = createSignal("");
  const [fromName, setFromName] = createSignal("");
  const [configured, setConfigured] = createSignal(false);
  const [testTo, setTestTo] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const apply = (data: {
    configured: boolean;
    host: string;
    port: number;
    security: Security;
    username: string;
    hasPassword: boolean;
    from: string;
    fromName: string;
  }) => {
    setConfigured(data.configured);
    setHost(data.host);
    setPort(data.configured ? String(data.port) : "");
    setSecurity(data.security);
    setUsername(data.username);
    setHasPassword(data.hasPassword);
    setFrom(data.from);
    setFromName(data.fromName);
    setPassword("");
  };
  onMount(async () => {
    const result = await client.GET("/api/v1/system/email");
    if (result.data) apply(result.data);
  });

  const run = async (work: () => Promise<string>) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      setNotice(await work());
    } catch (e) {
      setError(e instanceof Error ? e.message : "Something went wrong.");
    } finally {
      setBusy(false);
    }
  };

  const save = (clear = false) =>
    run(async () => {
      const portNumber = Number.parseInt(port(), 10);
      const result = await client.PUT("/api/v1/system/email", {
        body: clear
          ? { clear: true }
          : {
              host: host().trim(),
              port: Number.isFinite(portNumber) ? portNumber : undefined,
              security: security(),
              username: username().trim(),
              password: password() || undefined,
              from: from().trim(),
              fromName: fromName().trim(),
            },
      });
      if (!result.data) throw new Error(errorText(result.error, "Could not save the settings."));
      apply(result.data);
      return clear ? "Removed." : "Saved.";
    });

  const test = () =>
    run(async () => {
      const result = await client.POST("/api/v1/system/email/test", {
        body: { to: testTo().trim() },
      });
      if (!result.response.ok) {
        throw new Error(errorText(result.error, "The test message was not sent."));
      }
      return "Test message sent.";
    });

  return (
    <section class="mbl-card-section" data-testid="email-settings">
      <h2>
        Email <Show when={configured()}>{<Badge>On</Badge>}</Show>
      </h2>
      <p style={{ color: "var(--text-secondary)" }}>
        With a mail server, people can reset a forgotten password by email and use sign-in codes
        sent by email instead of an authenticator app. Use your email provider's SMTP settings,
        often with an app password.
      </p>
      <div style={{ display: "grid", gap: "8px", "max-width": "420px" }}>
        <label>
          SMTP server
          <input
            value={host()}
            onInput={(e) => setHost(e.currentTarget.value)}
            placeholder="smtp.example.com"
            autocomplete="off"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          Security
          <select
            value={security()}
            onChange={(e) => setSecurity(e.currentTarget.value as Security)}
            style={{ width: "100%" }}
          >
            <option value="starttls">STARTTLS (port 587)</option>
            <option value="tls">TLS (port 465)</option>
            <option value="none">None (local relay only)</option>
          </select>
        </label>
        <label>
          Port
          <input
            value={port()}
            inputmode="numeric"
            onInput={(e) => setPort(e.currentTarget.value)}
            placeholder="Usual port for the choice above"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          Username
          <input
            value={username()}
            onInput={(e) => setUsername(e.currentTarget.value)}
            autocomplete="off"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          Password
          <input
            type="password"
            value={password()}
            placeholder={hasPassword() ? "Saved; enter a new password to replace it" : ""}
            onInput={(e) => setPassword(e.currentTarget.value)}
            autocomplete="new-password"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          Sender address
          <input
            type="email"
            value={from()}
            onInput={(e) => setFrom(e.currentTarget.value)}
            placeholder="mbl@example.com"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          Sender name
          <input
            value={fromName()}
            onInput={(e) => setFromName(e.currentTarget.value)}
            placeholder="MBL"
            style={{ width: "100%" }}
          />
        </label>
      </div>
      <div style={{ display: "flex", gap: "8px", "margin-top": "12px", "flex-wrap": "wrap" }}>
        <Button onClick={() => void save()} disabled={busy()}>
          Save
        </Button>
        <Show when={configured()}>
          <Button variant="secondary" onClick={() => void save(true)} disabled={busy()}>
            Remove
          </Button>
        </Show>
      </div>
      <Show when={configured()}>
        <div
          style={{
            display: "flex",
            gap: "8px",
            "margin-top": "12px",
            "flex-wrap": "wrap",
            "align-items": "end",
          }}
        >
          <label>
            Send a test message to
            <input
              type="email"
              value={testTo()}
              onInput={(e) => setTestTo(e.currentTarget.value)}
            />
          </label>
          <Button variant="secondary" onClick={() => void test()} disabled={busy() || !testTo()}>
            Send test
          </Button>
        </div>
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger-text)" }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ color: "var(--success-text)" }}>
          {notice()}
        </p>
      </Show>
    </section>
  );
}
