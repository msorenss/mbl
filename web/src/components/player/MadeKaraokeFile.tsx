import { createSignal, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import { Button } from "../ui";
import RejectKaraokeFile from "./RejectUsdbFile";

/** For admins: takes away the karaoke file MBL made for a song, or lets it be made again. */
export default function MadeKaraokeFile(props: {
  itemId: number;
  /** A video from a site instead (`youtube:<id>`). */
  songKey?: string;
  state: "made" | "rejected";
  onChanged: () => void;
}) {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const again = async () => {
    setBusy(true);
    setError("");
    const result = await (props.songKey
      ? client.POST("/api/v1/online/songs/{key}/karaoke/made", {
          params: { path: { key: props.songKey } },
        })
      : client.POST("/api/v1/items/{id}/karaoke/made", {
          params: { path: { id: props.itemId } },
        })
    ).catch(() => undefined);
    setBusy(false);
    if (result?.response.ok) props.onChanged();
    else setError(apiErrorMessage(result?.error, "Could not make the karaoke file again."));
  };
  return (
    <Show
      when={props.state === "rejected"}
      fallback={
        <RejectKaraokeFile
          itemId={props.itemId}
          songKey={props.songKey}
          file="made"
          onRejected={props.onChanged}
        />
      }
    >
      <Button size="sm" variant="secondary" disabled={busy()} onClick={() => void again()}>
        Make the karaoke file again
      </Button>
      <Show when={error()}>
        <small role="alert" style={{ color: "var(--danger-text)" }}>
          {error()}
        </small>
      </Show>
    </Show>
  );
}
