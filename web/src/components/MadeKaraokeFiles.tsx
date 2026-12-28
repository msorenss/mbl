import { createEffect, createSignal, on, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { Switch } from "./ui";

type Setting = components["schemas"]["KaraokeMadeSetting"];

/** Administration → AI: whether MBL makes karaoke files itself for songs without one. */
export default function MadeKaraokeFiles(props: {
  /** Changes when a voice model is installed or removed. */
  installed: string;
}) {
  const [setting, setSetting] = createSignal<Setting | null>(null);
  const [error, setError] = createSignal("");
  const load = async () => {
    const result = await client.GET("/api/v1/karaoke/made").catch(() => undefined);
    if (result?.data) setSetting(result.data);
  };
  onMount(() => void load());
  createEffect(
    on(
      () => props.installed,
      () => void load(),
      { defer: true },
    ),
  );
  const change = async (enabled: boolean) => {
    setError("");
    const result = await client
      .PUT("/api/v1/karaoke/made", { body: { enabled } })
      .catch(() => undefined);
    if (result?.data) setSetting(result.data);
    else setError(apiErrorMessage(result?.error, "Could not save the AI settings."));
  };
  const small = { margin: "8px 0 0", "font-size": "13px" };
  return (
    <Show when={setting()}>
      {(found) => (
        <div data-testid="made-karaoke-files" style={{ "margin-bottom": "16px" }}>
          <h3 style={{ "font-size": "15px", margin: "0 0 8px" }}>Karaoke files made with AI</h3>
          <Switch
            checked={found().enabled}
            onChange={(on: boolean) => void change(on)}
            label="Make karaoke files with AI"
          />
          <p style={{ ...small, color: "var(--text-secondary)" }}>
            For songs with timed lyrics but no karaoke file: MBL separates the voice and puts the
            words on its notes. Your own files and those from USDB always come first. The processor
            does the work, one song at a time, when nobody is playing anything. The notes can be
            wrong, and give no points.
          </p>
          <p style={{ ...small, color: "var(--text-secondary)" }}>
            When this is off, MBL makes no files by itself. You can still make one for a song in the
            karaoke view, and files already made are used.
          </p>
          <Show when={!found().engineInstalled}>
            <p style={small}>Voice separation is not installed yet: install it above.</p>
          </Show>
          <Show when={(found().songs ?? 0) > 0}>
            <p style={small}>
              <span>Songs with a file made by MBL:</span> <span>{found().songs}</span>
            </p>
          </Show>
          <Show when={error()}>
            <p role="alert" style={{ ...small, color: "var(--danger-text)" }}>
              {error()}
            </p>
          </Show>
        </div>
      )}
    </Show>
  );
}
