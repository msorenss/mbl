import { createSignal, For, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";
import { Button } from "../ui/Button";

type Upload = components["schemas"]["OtherUpload"];

/** Finds other uploads of a YouTube video that did not start. */
export default function OtherUploads(props: {
  url: string;
  title: string;
  onPlay: (url: string, title: string) => void;
}) {
  const [uploads, setUploads] = createSignal<Upload[]>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const find = async () => {
    setBusy(true);
    setError("");
    const failed = "Could not search for other uploads.";
    try {
      const result = await client.GET("/api/v1/online/other-uploads", {
        params: { query: { url: props.url, title: props.title } },
      });
      if (result.data) setUploads(result.data);
      else setError(apiErrorMessage(result.error, failed));
    } catch {
      setError(failed);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div style={{ margin: "8px 0" }}>
      <Show
        when={uploads()}
        fallback={
          <Button type="button" variant="secondary" disabled={busy()} onClick={() => void find()}>
            {busy() ? "Searching…" : "Find another upload"}
          </Button>
        }
      >
        {(found) => (
          <Show when={found().length > 0} fallback={<p>No other uploads were found.</p>}>
            <ul
              aria-label="Other uploads"
              style={{ margin: 0, padding: 0, "list-style": "none", display: "grid", gap: "6px" }}
            >
              <For each={found()}>
                {(upload) => (
                  <li>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => props.onPlay(upload.url, upload.title)}
                    >
                      ▶ {upload.title}
                    </Button>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        )}
      </Show>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
    </div>
  );
}
