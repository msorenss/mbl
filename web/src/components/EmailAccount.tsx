import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { Badge, Button } from "./ui";

interface MyEmail {
  email?: string | null;
  verified: boolean;
  twoFactor: boolean;
  available: boolean;
}

const errorText = (error: unknown, fallback: string) =>
  (error as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

/** Account page: your email address (for password resets) and sign-in codes by email. */
export default function EmailAccount() {
  const [info, setInfo] = createSignal<MyEmail | null>(null);
  const [address, setAddress] = createSignal("");
  const [code, setCode] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const apply = (data: MyEmail) => {
    setInfo(data);
    setAddress(data.email ?? "");
    setCode("");
    setPassword("");
  };
  onMount(async () => {
    const result = await client.GET("/api/v1/users/me/email");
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

  const saveAddress = () =>
    run(async () => {
      const result = await client.PUT("/api/v1/users/me/email", {
        body: { email: address().trim() || undefined },
      });
      if (!result.data) throw new Error(errorText(result.error, "Could not save the address."));
      apply(result.data);
      if (!result.data.email) return "Removed.";
      return result.data.verified
        ? "Saved."
        : "A confirmation code was sent to the address. Enter it below.";
    });

  const verify = () =>
    run(async () => {
      const result = await client.POST("/api/v1/users/me/email/verify", {
        body: { code: code().trim() },
      });
      if (!result.data) throw new Error(errorText(result.error, "The code was not accepted."));
      apply(result.data);
      return "Address confirmed.";
    });

  const resend = () =>
    run(async () => {
      const result = await client.POST("/api/v1/users/me/email/resend");
      if (!result.response.ok) throw new Error(errorText(result.error, "No code was sent."));
      return "A new code was sent.";
    });

  const setTwoFactor = (enabled: boolean) =>
    run(async () => {
      const result = await client.PUT("/api/v1/users/me/email/two-factor", {
        body: { enabled, password: password() },
      });
      if (!result.data) throw new Error(errorText(result.error, "Could not change it."));
      apply(result.data);
      return enabled ? "Sign-in now asks for a code sent by email." : "Turned off.";
    });

  const pending = () => Boolean(info()?.email && !info()?.verified);

  return (
    <section
      class="mbl-card-section"
      data-testid="email-account"
      style={{ display: "grid", gap: "12px" }}
    >
      <h2 style={{ margin: 0, "font-size": "18px" }}>
        Email{" "}
        <Show when={info()?.verified}>
          <Badge>Confirmed</Badge>
        </Show>
      </h2>
      <Show
        when={info()?.available || info()?.email}
        fallback={
          <p style={{ margin: 0, color: "var(--text-secondary)" }}>
            This server cannot send email yet. An administrator sets it up under Server settings.
          </p>
        }
      >
        <p style={{ margin: 0, color: "var(--text-secondary)" }}>
          With a confirmed address you can reset a forgotten password from the sign-in page.
        </p>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap", "align-items": "end" }}>
          <label>
            Email address
            <input
              type="email"
              autocomplete="email"
              value={address()}
              onInput={(e) => setAddress(e.currentTarget.value)}
            />
          </label>
          <Button
            onClick={() => void saveAddress()}
            disabled={busy() || address().trim() === (info()?.email ?? "")}
          >
            Save
          </Button>
        </div>
        <Show when={pending()}>
          <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap", "align-items": "end" }}>
            <label>
              Confirmation code
              <input
                inputmode="numeric"
                autocomplete="one-time-code"
                maxlength={6}
                value={code()}
                onInput={(e) => setCode(e.currentTarget.value)}
              />
            </label>
            <Button onClick={() => void verify()} disabled={busy() || code().trim().length < 6}>
              Confirm
            </Button>
            <Button variant="secondary" onClick={() => void resend()} disabled={busy()}>
              Send a new code
            </Button>
          </div>
        </Show>
        <Show when={info()?.verified}>
          <div style={{ display: "grid", gap: "8px" }}>
            <strong>Sign-in codes by email</strong>
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              {info()?.twoFactor
                ? "On: after your password, sign-in asks for a code sent to this address. An authenticator app, if you have one, is used instead."
                : "Off. Turn on to be asked for a code sent to this address after your password, if you do not use an authenticator app."}
            </p>
            <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap", "align-items": "end" }}>
              <label>
                Your password
                <input
                  type="password"
                  autocomplete="current-password"
                  value={password()}
                  onInput={(e) => setPassword(e.currentTarget.value)}
                />
              </label>
              <Button
                onClick={() => void setTwoFactor(!info()?.twoFactor)}
                disabled={busy() || !password()}
              >
                {info()?.twoFactor ? "Turn off" : "Turn on"}
              </Button>
            </div>
          </div>
        </Show>
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0, color: "var(--danger)" }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ margin: 0, color: "var(--success)" }}>
          {notice()}
        </p>
      </Show>
    </section>
  );
}
