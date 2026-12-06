import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import { currentSubscription, disablePush, enablePush, pushProblem } from "../utils/push";
import { Badge, Button } from "./ui";

interface Device {
  endpoint: string;
  device?: string | null;
  createdAt: number;
}

/** Account page: notices on this device when no MBL tab is open (movie nights). */
export default function PushNotices() {
  const problem = pushProblem();
  const [here, setHere] = createSignal<string | null>(null);
  const [devices, setDevices] = createSignal<Device[]>([]);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const load = async () => {
    const [status, subscription] = await Promise.all([
      client.GET("/api/v1/push"),
      currentSubscription().catch(() => null),
    ]);
    const list = status.data?.devices ?? [];
    setDevices(list);
    const mine = subscription?.endpoint ?? null;
    setHere(mine && list.some((d) => d.endpoint === mine) ? mine : null);
  };
  onMount(() => void load());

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
      await load().catch(() => undefined);
    }
  };

  const remove = (endpoint: string) =>
    run(async () => {
      await client.DELETE("/api/v1/push/subscriptions", { body: { endpoint } });
      return "Removed.";
    });

  const test = () =>
    run(async () => {
      const result = await client.POST("/api/v1/push/test");
      if (!result.data) {
        const message = (result.error as { message?: string } | undefined)?.message;
        throw new Error(message?.replace(/^[a-z_]+:\s*/, "") || "No notice was sent.");
      }
      return result.data.failed
        ? `Sent to ${result.data.sent} of ${result.data.sent + result.data.failed} devices.`
        : "A test notice was sent.";
    });

  return (
    <section
      class="mbl-card-section"
      data-testid="push-notices"
      style={{ display: "grid", gap: "12px" }}
    >
      <h2 style={{ margin: 0, "font-size": "18px" }}>
        Notices{" "}
        <Show when={here()}>
          <Badge>On for this device</Badge>
        </Show>
      </h2>
      <p style={{ margin: 0, color: "var(--text-secondary)" }}>
        Movie-night invitations and results reach this device even when MBL is closed.
      </p>
      <Show
        when={!problem}
        fallback={<p style={{ margin: 0, color: "var(--text-secondary)" }}>{problem}</p>}
      >
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Show
            when={here()}
            fallback={
              <Button
                onClick={() =>
                  void run(async () => {
                    await enablePush();
                    return "Notices are on for this device.";
                  })
                }
                disabled={busy()}
              >
                Turn on for this device
              </Button>
            }
          >
            <Button
              variant="secondary"
              onClick={() =>
                void run(async () => {
                  await disablePush();
                  return "Notices are off for this device.";
                })
              }
              disabled={busy()}
            >
              Turn off for this device
            </Button>
          </Show>
          <Show when={devices().length > 0}>
            <Button variant="secondary" onClick={() => void test()} disabled={busy()}>
              Send a test notice
            </Button>
          </Show>
        </div>
      </Show>
      <Show when={devices().length > 0}>
        <ul style={{ margin: 0, padding: 0, "list-style": "none", display: "grid", gap: "6px" }}>
          <For each={devices()}>
            {(device) => (
              <li style={{ display: "flex", gap: "8px", "align-items": "center" }}>
                <span style={{ flex: 1 }}>
                  {device.device || "A browser"}
                  {device.endpoint === here() ? " (this device)" : ""}
                </span>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => void remove(device.endpoint)}
                  disabled={busy()}
                >
                  Remove
                </Button>
              </li>
            )}
          </For>
        </ul>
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
