import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import { Button } from "./ui";

/** "4.8 MB", "1.2 GB". */
export function size(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${(bytes / 1e6).toFixed(1)} MB`;
}

/** Administration → AI: the videos MBL has separated, what they take, and Remove (Y7e). */
export default function SeparatedVideos(props: { limitGb: number }) {
  const [error, setError] = createSignal("");
  const [list, { refetch }] = createResource(
    () => ({ limit: props.limitGb }),
    async () => (await client.GET("/api/v1/karaoke/video-stems/videos")).data,
  );
  const remove = async (key: string) => {
    setError("");
    const result = await client.DELETE("/api/v1/karaoke/video-stems/videos/{key}", {
      params: { path: { key } },
    });
    if (result.error) setError(apiErrorMessage(result.error, "Could not remove it."));
    void refetch();
  };
  return (
    <Show when={(list.latest?.videos?.length ?? 0) > 0 && list.latest}>
      {(found) => (
        <details style={{ "margin-top": "12px" }}>
          <summary>
            <span>Separated videos</span> · {found().videos.length} · {size(found().totalBytes)}
          </summary>
          <Show when={error()}>
            <p role="alert" style={{ color: "var(--danger-text)", "font-size": "13px" }}>
              {error()}
            </p>
          </Show>
          <ul style={{ "list-style": "none", margin: "8px 0 0", padding: 0 }}>
            <For each={found().videos}>
              {(video) => (
                <li
                  style={{
                    display: "flex",
                    gap: "12px",
                    "align-items": "center",
                    "justify-content": "space-between",
                    padding: "6px 0",
                    "border-top": "1px solid var(--border)",
                    "font-size": "13px",
                  }}
                >
                  <div style={{ "min-width": 0 }}>
                    <div style={{ "overflow-wrap": "anywhere" }}>
                      {[video.artist, video.title].filter(Boolean).join(" – ") || video.songKey}
                    </div>
                    <div style={{ color: "var(--text-secondary)" }}>
                      {size(video.bytes)} · <span>Last played</span>{" "}
                      {new Date(video.lastPlayedAtMs).toLocaleDateString()}
                    </div>
                  </div>
                  <Button variant="ghost" size="sm" onClick={() => void remove(video.songKey)}>
                    Remove
                  </Button>
                </li>
              )}
            </For>
          </ul>
        </details>
      )}
    </Show>
  );
}
