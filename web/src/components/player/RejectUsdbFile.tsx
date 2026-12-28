import { createSignal, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import { Button } from "../ui";

/**
 * "Wrong karaoke file" (admins), for a file from USDB that MBL keeps itself or one it made:
 * takes it away for everyone after a second press. MBL then looks for another one on USDB,
 * never this one again.
 */
export default function RejectUsdbFile(props: {
  itemId: number;
  /** A video from a site instead (`youtube:<id>`). */
  songKey?: string;
  /** The USDB song the file is from, or the one MBL made. */
  file: number | "made";
  onRejected: () => void;
}) {
  const [asking, setAsking] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const reject = async () => {
    setBusy(true);
    setError("");
    const item = { id: props.itemId };
    const video = props.songKey ? { key: props.songKey } : undefined;
    const send = () => {
      if (props.file === "made") {
        return video
          ? client.DELETE("/api/v1/online/songs/{key}/karaoke/made", { params: { path: video } })
          : client.DELETE("/api/v1/items/{id}/karaoke/made", { params: { path: item } });
      }
      const query = { songId: props.file };
      return video
        ? client.DELETE("/api/v1/online/songs/{key}/karaoke/usdb", {
            params: { path: video, query },
          })
        : client.DELETE("/api/v1/items/{id}/karaoke/usdb", { params: { path: item, query } });
    };
    const result = await send().catch(() => undefined);
    setBusy(false);
    // Not found: somebody else took it away, and the words on the screen are old.
    if (result?.response.ok || result?.response.status === 404) {
      setAsking(false);
      props.onRejected();
      return;
    }
    setError(apiErrorMessage(result?.error, "Could not take the karaoke file away."));
  };
  return (
    <Show
      when={asking()}
      fallback={
        <Button size="sm" variant="secondary" onClick={() => setAsking(true)}>
          Wrong karaoke file
        </Button>
      }
    >
      <div
        role="alert"
        style={{ display: "grid", gap: "8px", "max-width": "420px", "white-space": "normal" }}
      >
        <small>
          {props.file === "made"
            ? "Take away the karaoke file MBL made, for everyone? It is not made again until you ask for it."
            : "Take away the karaoke file from USDB for everyone? MBL looks for another one and does not fetch this one again."}
        </small>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Button size="sm" disabled={busy()} onClick={() => void reject()}>
            Take it away
          </Button>
          <Button size="sm" variant="ghost" disabled={busy()} onClick={() => setAsking(false)}>
            Keep it
          </Button>
        </div>
        <Show when={error()}>
          <small style={{ color: "var(--danger-text)" }}>{error()}</small>
        </Show>
      </div>
    </Show>
  );
}
