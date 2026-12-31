import { createResource, createSignal, Show } from "solid-js";
import client from "../api/client";
import { useAuth } from "../context/AuthContext";
import { Button } from "./ui";

/** Login page: sign in as the person this device belongs to in Tailscale, when that is allowed. */
export default function TailscaleSignIn() {
  const { adoptToken } = useAuth();
  const [name] = createResource(async () => {
    const res = await client.GET("/api/v1/auth/tailscale").catch(() => undefined);
    return res?.data?.name ?? null;
  });
  const [busy, setBusy] = createSignal(false);
  const [failed, setFailed] = createSignal(false);

  const signIn = async () => {
    setBusy(true);
    setFailed(false);
    const res = await client.POST("/api/v1/auth/tailscale").catch(() => undefined);
    if (res?.data) await adoptToken(res.data.token);
    else setFailed(true);
    setBusy(false);
  };

  return (
    <Show when={name()}>
      {(who) => (
        <div style={{ display: "grid", gap: "10px", "margin-top": "18px" }}>
          <Button variant="secondary" disabled={busy()} onClick={() => void signIn()}>
            {`Continue as ${who()} with Tailscale`}
          </Button>
          <Show when={failed()}>
            <p role="alert" style={{ margin: 0 }}>
              Could not sign in with Tailscale. Use your password instead.
            </p>
          </Show>
        </div>
      )}
    </Show>
  );
}
