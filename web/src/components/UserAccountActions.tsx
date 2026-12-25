import { createSignal, Show } from "solid-js";
import client from "../api/client";
import { Button, Dialog } from "./ui";

type Target = {
  id: number;
  username: string;
  twoFactor?: boolean | null;
  email?: string | null;
};

/** Admin actions for another account: password, email, two-factor, signing out everywhere. */
export default function UserAccountActions(props: { user: Target; onChanged: () => void }) {
  const [open, setOpen] = createSignal(false);
  const [mode, setMode] = createSignal<"link" | "temporary">("link");
  const [temporary, setTemporary] = createSignal("");
  const [link, setLink] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const reason = (value: unknown, fallback: string) =>
    (value as { message?: string } | undefined)?.message?.replace(/^[a-z_]+:\s*/, "") || fallback;

  const reset = async () => {
    setBusy(true);
    setError("");
    setNotice("");
    setLink("");
    try {
      const result = await client.POST("/api/v1/users/{id}/password-reset", {
        params: { path: { id: props.user.id } },
        body: mode() === "temporary" ? { temporaryPassword: temporary() } : {},
      });
      if (!result.data) throw new Error(reason(result.error, "Could not reset the password."));
      if (result.data.code) {
        setLink(`${window.location.origin}/reset/${result.data.code}`);
      } else {
        setNotice("Temporary password set. They choose a new one when they sign in.");
        setTemporary("");
      }
      props.onChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not reset the password.");
    } finally {
      setBusy(false);
    }
  };

  const disableTotp = async () => {
    if (!confirm(`Turn off two-factor authentication for ${props.user.username}?`)) return;
    const result = await client.POST("/api/v1/users/{id}/totp/disable", {
      params: { path: { id: props.user.id } },
    });
    if (result.response.ok) props.onChanged();
    else alert(reason(result.error, "Could not turn off two-factor authentication."));
  };

  const signOut = async () => {
    if (!confirm(`Sign ${props.user.username} out on every device? The password stays the same.`))
      return;
    const result = await client.POST("/api/v1/users/{id}/sign-out", {
      params: { path: { id: props.user.id } },
    });
    if (result.response.ok) alert(`${props.user.username} is signed out on every device.`);
    else alert(reason(result.error, "Could not sign them out."));
  };

  const setEmail = async () => {
    const next = prompt(
      `Email address for ${props.user.username} (empty removes it). It counts as confirmed.`,
      props.user.email ?? "",
    );
    if (next === null) return;
    const result = await client.PUT("/api/v1/users/{id}/email", {
      params: { path: { id: props.user.id } },
      body: { email: next.trim() || undefined },
    });
    if (result.response.ok) props.onChanged();
    else alert(reason(result.error, "Could not set the email address."));
  };

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(link());
      setNotice("Copied.");
    } catch {
      setNotice("Select the link and copy it.");
    }
  };

  const small = {
    background: "transparent",
    border: "none",
    color: "var(--text-secondary)",
    cursor: "pointer",
    padding: "4px 8px",
    "font-size": "12px",
  } as const;

  return (
    <>
      <button type="button" style={small} onClick={() => setOpen(true)}>
        Reset password
      </button>
      <button type="button" style={small} onClick={() => void setEmail()}>
        {props.user.email ? "Change email" : "Set email"}
      </button>
      <Show when={props.user.twoFactor}>
        <button type="button" style={small} onClick={() => void disableTotp()}>
          Turn off 2FA
        </button>
      </Show>
      <button type="button" style={small} onClick={() => void signOut()}>
        Sign out everywhere
      </button>
      <Dialog
        open={open()}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) {
            setLink("");
            setError("");
            setNotice("");
          }
        }}
        title={`Reset the password for ${props.user.username}`}
      >
        <div style={{ display: "grid", gap: "10px", "text-align": "left" }}>
          <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
            <input
              type="radio"
              name="reset-mode"
              checked={mode() === "link"}
              onChange={() => setMode("link")}
            />
            A one-time link (24 hours) that you send them
          </label>
          <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
            <input
              type="radio"
              name="reset-mode"
              checked={mode() === "temporary"}
              onChange={() => setMode("temporary")}
            />
            A temporary password they must change
          </label>
          <Show when={mode() === "temporary"}>
            <label>
              Temporary password
              <input
                type="text"
                autocomplete="off"
                value={temporary()}
                onInput={(e) => setTemporary(e.currentTarget.value)}
                style={{ width: "100%" }}
              />
            </label>
          </Show>
          <p style={{ margin: 0, "font-size": "12px", color: "var(--text-secondary)" }}>
            They are signed out on every device.
          </p>
          <div>
            <Button
              onClick={() => void reset()}
              disabled={busy() || (mode() === "temporary" && temporary().length < 8)}
            >
              Reset password
            </Button>
          </div>
          <Show when={link()}>
            <div style={{ display: "grid", gap: "6px" }}>
              <span style={{ "font-size": "13px" }}>
                Send this link to them. It is shown only now and works once.
              </span>
              <code style={{ "overflow-wrap": "anywhere", padding: "8px" }}>{link()}</code>
              <div>
                <Button variant="secondary" onClick={() => void copy()}>
                  Copy link
                </Button>
              </div>
            </div>
          </Show>
          <Show when={error()}>
            <p role="alert" style={{ margin: 0, color: "var(--danger-text)" }}>
              {error()}
            </p>
          </Show>
          <Show when={notice()}>
            <p role="status" style={{ margin: 0, color: "var(--success-text)" }}>
              {notice()}
            </p>
          </Show>
        </div>
      </Dialog>
    </>
  );
}
