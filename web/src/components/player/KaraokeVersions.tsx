import { createSignal, For, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";
import { Button } from "../ui/Button";

type Version = components["schemas"]["KaraokeVersion"];

/** Finds instrumental videos of the song, which borrow its lyrics and notes (karaoke K7 Y7d). */
export default function KaraokeVersions(props: {
  songKey: string;
  onPlay: (url: string, title: string) => void;
}) {
  const [versions, setVersions] = createSignal<Version[]>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const find = async () => {
    if (versions()) {
      setVersions(undefined);
      return;
    }
    setBusy(true);
    setError("");
    const result = await client.GET("/api/v1/online/songs/{key}/versions", {
      params: { path: { key: props.songKey } },
    });
    setBusy(false);
    if (result.data) setVersions(result.data);
    else setError(apiErrorMessage(result.error, "Could not search for karaoke versions."));
  };
  return (
    <div style={{ "margin-top": "8px" }}>
      <Button
        type="button"
        variant="secondary"
        disabled={busy()}
        aria-expanded={Boolean(versions())}
        onClick={() => void find()}
      >
        {busy() ? "Searching…" : "Karaoke versions"}
      </Button>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
      <Show when={versions()}>
        {(found) => (
          <Show when={found().length > 0} fallback={<p>No karaoke versions were found.</p>}>
            <p class="mbl-help" style={{ margin: "8px 0" }}>
              Videos without the singer. They use this song's lyrics and notes.
            </p>
            <ul
              style={{ margin: 0, padding: 0, "list-style": "none", display: "grid", gap: "6px" }}
            >
              <For each={found()}>
                {(version) => (
                  <li>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => props.onPlay(version.url, version.title)}
                    >
                      ▶ {version.title}
                    </Button>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        )}
      </Show>
    </div>
  );
}
