import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { Button, SegmentedControl } from "./ui";
import {
  Command,
  guessPlatform,
  type Platform,
  YTDLP_PLUGIN,
  ytdlpUpdateCommands,
} from "./WebTvSetupGuide";

type PluginCheck = components["schemas"]["ExternalPluginCheck"];

/**
 * The yt-dlp plugin runs in a container MBL does not touch, so a new MBL does not update it.
 * This asks its version and, when MBL knows a newer one, gives the commands that update it.
 */
export default function PluginUpdate(props: { onChanged?: () => void }) {
  const [platform, setPlatform] = createSignal<Platform>(guessPlatform());
  const [check, setCheck] = createSignal<PluginCheck>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");

  const ask = async (pressed: boolean) => {
    setBusy(true);
    setError("");
    const res = await client.POST("/api/v1/plugin-host/plugins/{id}/check", {
      params: { path: { id: YTDLP_PLUGIN } },
    });
    setBusy(false);
    if (res.data) {
      setCheck(res.data);
      if (res.data.manifestChanged) props.onChanged?.();
    }
    // Unasked, a plugin that does not answer is no news here: Test the plugin tells it.
    if (pressed && (!res.data || res.data.problem))
      setError(res.data?.problem ?? apiErrorMessage(res.error, "Could not test the plugin."));
  };
  onMount(() => void ask(false).catch(() => setBusy(false)));

  return (
    <Show when={check()?.updateAvailable && check()}>
      {(found) => (
        <div style={{ display: "grid", gap: "8px" }}>
          <strong style={{ color: "var(--warning-text)" }}>
            A new version of the YouTube plugin is available.
          </strong>
          <span style={{ "font-size": "14px" }}>
            {`${found().version ?? ""} → ${found().latestVersion ?? ""}`}
          </span>
          <span style={{ "font-size": "14px", color: "var(--text-secondary)" }}>
            It runs in its own container, so it is not updated together with MBL. Run these commands
            in a terminal on the machine MBL runs on. The token and the cookies are kept.
          </span>
          <SegmentedControl
            ariaLabel="Operating system"
            value={platform()}
            onChange={setPlatform}
            options={[
              { value: "windows", label: "Windows" },
              { value: "mac", label: "macOS" },
              { value: "linux", label: "Linux" },
            ]}
          />
          <Command text={ytdlpUpdateCommands(platform())} />
          <Show when={error()}>
            <p role="alert" style={{ color: "var(--danger-text)", margin: 0 }}>
              {error()}
            </p>
          </Show>
          <div>
            <Button size="sm" variant="secondary" disabled={busy()} onClick={() => void ask(true)}>
              {busy() ? "Testing…" : "Check again"}
            </Button>
          </div>
        </div>
      )}
    </Show>
  );
}
