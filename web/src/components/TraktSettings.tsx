import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { serverReason } from "../api/errors";
import { Badge, Button } from "./ui";

/** Server settings: the Trakt app MBL uses so people can sync their own ratings. */
export default function TraktSettings() {
  const [clientId, setClientId] = createSignal("");
  const [secret, setSecret] = createSignal("");
  const [hasSecret, setHasSecret] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const apply = (data: { clientId: string; hasClientSecret: boolean }) => {
    setClientId(data.clientId);
    setHasSecret(data.hasClientSecret);
    setSecret("");
  };
  onMount(async () => {
    const result = await client.GET("/api/v1/system/trakt");
    if (result.data) apply(result.data);
  });

  const save = async (clear = false) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const result = await client.PUT("/api/v1/system/trakt", {
        body: clear
          ? { clear: true }
          : { clientId: clientId().trim(), clientSecret: secret().trim() || undefined },
      });
      if (!result.data) {
        const message = serverReason(result.error);
        throw new Error(message?.replace(/^[a-z_]+:\s*/, "") || "Could not save the Trakt app.");
      }
      apply(result.data);
      setNotice(clear ? "Removed." : "Saved.");
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save the Trakt app.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="mbl-card-section">
      <h2>
        Trakt <Show when={clientId() && hasSecret()}>{<Badge>On</Badge>}</Show>
      </h2>
      <p style={{ color: "var(--text-secondary)" }}>
        With a Trakt app, people connect their own Trakt accounts under Account and their ratings
        sync both ways. Create an app on trakt.tv (Settings, Your API Apps) with the redirect URI
        urn:ietf:wg:oauth:2.0:oob, then enter its client ID and secret.
      </p>
      <div style={{ display: "grid", gap: "8px", "max-width": "420px" }}>
        <label>
          Client ID
          <input
            value={clientId()}
            onInput={(e) => setClientId(e.currentTarget.value)}
            autocomplete="off"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          Client secret
          <input
            type="password"
            value={secret()}
            placeholder={hasSecret() ? "Saved; enter a new secret to replace it" : ""}
            onInput={(e) => setSecret(e.currentTarget.value)}
            autocomplete="off"
            style={{ width: "100%" }}
          />
        </label>
      </div>
      <div style={{ display: "flex", gap: "8px", "margin-top": "12px", "flex-wrap": "wrap" }}>
        <Button onClick={() => void save()} disabled={busy()}>
          Save
        </Button>
        <Show when={hasSecret()}>
          <Button variant="secondary" onClick={() => void save(true)} disabled={busy()}>
            Remove
          </Button>
        </Show>
      </div>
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
