import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { Badge, Button } from "./ui";

/** Admin switch for the Jellyfin-compatible API used by Infuse, Swiftfin, Findroid and others. */
export default function JellyfinSettings() {
  const [enabled, setEnabled] = createSignal(false);
  const [loaded, setLoaded] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  onMount(async () => {
    const settings = await client.GET("/api/v1/system/settings");
    if (!settings.data) {
      setError("Could not load the Jellyfin setting.");
      return;
    }
    setEnabled(settings.data.jellyfinApiEnabled === true);
    setLoaded(true);
  });

  const save = async (e: Event) => {
    e.preventDefault();
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.PATCH("/api/v1/system/settings", {
      body: { jellyfinApiEnabled: enabled() },
    });
    setBusy(false);
    if (!result.data) {
      setError("Could not save the Jellyfin setting.");
      return;
    }
    setEnabled(result.data.jellyfinApiEnabled === true);
    setNotice(
      result.data.jellyfinApiEnabled
        ? "Saved. Jellyfin apps can now sign in to MBL."
        : "Saved. Jellyfin apps can no longer connect.",
    );
  };

  return (
    <div
      style={{
        background: "var(--bg-surface)",
        border: "1px solid var(--border)",
        "border-radius": "var(--radius-lg)",
        padding: "24px",
        "margin-bottom": "24px",
      }}
    >
      <div
        style={{ display: "flex", "align-items": "center", gap: "10px", "margin-bottom": "12px" }}
      >
        <h2 style={{ margin: 0, "font-size": "18px", "font-weight": "700" }}>Jellyfin apps</h2>
        <Badge variant={enabled() ? "success" : "default"}>{enabled() ? "On" : "Off"}</Badge>
      </div>
      <p
        style={{
          "font-size": "13px",
          color: "var(--text-secondary)",
          "line-height": "1.6",
          "margin-bottom": "16px",
        }}
      >
        Apps made for Jellyfin, such as Infuse, Swiftfin, Findroid and Streamyfin, can sign in to
        MBL with an MBL account and see the same libraries. Accounts with two-step sign-in use the
        app's Quick Connect code, which you approve under Sign in a device.
      </p>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger-text)", margin: "0 0 12px" }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ margin: "0 0 12px" }}>
          {notice()}
        </p>
      </Show>
      <Show when={loaded()}>
        <form onSubmit={save} style={{ display: "grid", gap: "16px" }}>
          <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
            <input
              type="checkbox"
              class="mbl-switch"
              checked={enabled()}
              onChange={(e) => setEnabled(e.currentTarget.checked)}
            />
            <span style={{ "font-size": "14px", "font-weight": "600" }}>
              Let Jellyfin apps connect
            </span>
          </label>
          <div>
            <Button type="submit" variant="primary" size="md" disabled={busy()}>
              {busy() ? "Saving…" : "Save"}
            </Button>
          </div>
        </form>
      </Show>
    </div>
  );
}
