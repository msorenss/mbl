import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import { serverReason } from "../api/errors";
import { useI18n } from "../i18n";
import { Badge, Button } from "./ui";

type Security = "starttls" | "tls" | "none";

/** Mail services whose settings MBL knows; a person gives only the address and app password. */
const SERVICES = {
  gmail: {
    name: "Gmail",
    host: "smtp.gmail.com",
    port: 587,
    security: "starttls",
    passwords: "https://myaccount.google.com/apppasswords",
  },
  icloud: {
    name: "iCloud",
    host: "smtp.mail.me.com",
    port: 587,
    security: "starttls",
    passwords: "https://account.apple.com",
  },
  yahoo: {
    name: "Yahoo",
    host: "smtp.mail.yahoo.com",
    port: 465,
    security: "tls",
    passwords: "https://login.yahoo.com/account/security",
  },
} as const;
type Service = keyof typeof SERVICES;
const serviceOf = (host: string) =>
  (Object.keys(SERVICES) as Service[]).find((key) => SERVICES[key].host === host);

/** The address this page is open at, unless only this computer can open it. */
const ownAddress = () =>
  /^(localhost|127\.|\[::1\])/.test(location.hostname) ? "" : location.origin;

const errorText = (error: unknown, fallback: string) => serverReason(error) || fallback;

/** Server settings: the mail server MBL sends password resets and sign-in codes through. */
export default function EmailSettings() {
  const { t } = useI18n();
  const [host, setHost] = createSignal("");
  const [port, setPort] = createSignal("");
  const [security, setSecurity] = createSignal<Security>("starttls");
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");
  // The server the stored password is for.
  const [passwordHost, setPasswordHost] = createSignal<string>();
  const [from, setFrom] = createSignal("");
  const [fromName, setFromName] = createSignal("");
  const [configured, setConfigured] = createSignal(false);
  const [service, setService] = createSignal<Service | "other">("gmail");
  const [linkBase, setLinkBase] = createSignal(ownAddress());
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
    linkBase?: string;
  }) => {
    setConfigured(data.configured);
    setHost(data.host);
    setPort(data.configured ? String(data.port) : "");
    setSecurity(data.security);
    setUsername(data.username);
    setPasswordHost(data.hasPassword ? data.host : undefined);
    setFrom(data.from);
    setFromName(data.fromName);
    setLinkBase(data.linkBase || ownAddress());
    setTestTo(testTo() || data.from);
    // With a username of its own, the known service's short form does not fit.
    const known = data.username === data.from ? serviceOf(data.host) : undefined;
    setService(data.host ? (known ?? "other") : "gmail");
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

  const known = () => {
    const key = service();
    return key === "other" ? undefined : SERVICES[key];
  };

  const save = (clear = false) =>
    run(async () => {
      const portNumber = Number.parseInt(port(), 10);
      const preset = known();
      const result = await client.PUT("/api/v1/system/email", {
        body: clear
          ? { clear: true }
          : {
              ...(preset
                ? { host: preset.host, port: preset.port, security: preset.security }
                : {
                    host: host().trim(),
                    port: Number.isFinite(portNumber) ? portNumber : undefined,
                    security: security(),
                  }),
              username: (preset ? from() : username()).trim(),
              // Providers show app passwords in groups; the spaces are not part of them.
              password: (preset ? password().replace(/\s/g, "") : password()) || undefined,
              from: from().trim(),
              fromName: fromName().trim(),
              linkBase: linkBase().trim(),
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
        sent by email instead of an authenticator app.
      </p>
      <div style={{ display: "grid", gap: "8px", "max-width": "420px" }}>
        <label>
          Email service
          <select
            value={service()}
            onChange={(e) => setService(e.currentTarget.value as Service | "other")}
            style={{ width: "100%" }}
          >
            <For each={Object.keys(SERVICES) as Service[]}>
              {(key) => <option value={key}>{SERVICES[key].name}</option>}
            </For>
            <option value="other">Another mail server</option>
          </select>
        </label>
        <Show when={!known()}>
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
        </Show>
        <label>
          {known() ? "Email address" : "Sender address"}
          <input
            type="email"
            value={from()}
            onInput={(e) => setFrom(e.currentTarget.value)}
            placeholder="mbl@example.com"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          {known() ? "App password" : "Password"}
          <input
            type="password"
            value={password()}
            placeholder={
              passwordHost() === (known()?.host ?? host().trim())
                ? t("Saved; enter a new password to replace it")
                : ""
            }
            onInput={(e) => setPassword(e.currentTarget.value)}
            autocomplete="new-password"
            style={{ width: "100%" }}
          />
        </label>
        <Show when={known()}>
          {(preset) => (
            <p class="mbl-help">
              Not your ordinary password: make an app password for MBL in your account there.{" "}
              <a href={preset().passwords} target="_blank" rel="noreferrer">
                Make an app password
              </a>
            </p>
          )}
        </Show>
        <label>
          Sender name
          <input
            value={fromName()}
            onInput={(e) => setFromName(e.currentTarget.value)}
            placeholder="MBL"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          MBL's address in the emails
          <input
            type="url"
            value={linkBase()}
            onInput={(e) => setLinkBase(e.currentTarget.value)}
            placeholder="https://mbl.example.com"
            style={{ width: "100%" }}
          />
        </label>
        <p class="mbl-help">
          Links in emails lead there, so it has to work for the people who get them.
        </p>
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
