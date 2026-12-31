import { createSignal, Show } from "solid-js";
import client from "../api/client";
import { serverReason } from "../api/errors";
import { Button } from "./ui";

/** Change your own password; the server signs out your other devices. */
export default function ChangePasswordForm(props: { onDone?: () => void; current?: string }) {
  const [current, setCurrent] = createSignal("");
  const [next, setNext] = createSignal("");
  const [repeat, setRepeat] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [done, setDone] = createSignal(false);

  const submit = async (e: Event) => {
    e.preventDefault();
    setError("");
    setDone(false);
    if (next() !== repeat()) {
      setError("The new passwords are not the same.");
      return;
    }
    setBusy(true);
    try {
      const result = await client.POST("/api/v1/auth/password", {
        body: { currentPassword: current(), newPassword: next() },
      });
      if (!result.response.ok) {
        const message = serverReason(result.error);
        throw new Error(message?.replace(/^[a-z_]+:\s*/, "") || "Could not change the password.");
      }
      setCurrent("");
      setNext("");
      setRepeat("");
      setDone(true);
      props.onDone?.();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not change the password.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <form onSubmit={submit} style={{ display: "grid", gap: "8px", "max-width": "360px" }}>
      <label>
        {props.current ?? "Current password"}
        <input
          type="password"
          autocomplete="current-password"
          required
          value={current()}
          onInput={(e) => setCurrent(e.currentTarget.value)}
          style={{ width: "100%" }}
        />
      </label>
      <label>
        New password
        <input
          type="password"
          autocomplete="new-password"
          required
          minLength={8}
          value={next()}
          onInput={(e) => setNext(e.currentTarget.value)}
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
          Change password
        </Button>
      </div>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0, color: "var(--danger-text)" }}>
          {error()}
        </p>
      </Show>
      <Show when={done()}>
        <p role="status" style={{ margin: 0, color: "var(--success-text)" }}>
          Password changed. Your other devices are signed out.
        </p>
      </Show>
    </form>
  );
}
