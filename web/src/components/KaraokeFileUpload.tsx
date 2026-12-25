import { createSignal, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import { Button } from "./ui";

/** Largest UltraStar file the server takes. */
export const MAX_KARAOKE_FILE_BYTES = 512 * 1024;

/** Why a chosen file cannot be sent, or null when it can. */
export function karaokeFileProblem(file: { name: string; size: number }): string | null {
  if (!/\.txt$/i.test(file.name)) return "Choose an UltraStar .txt file.";
  if (file.size === 0) return "The file is empty.";
  if (file.size > MAX_KARAOKE_FILE_BYTES) return "The file is too large (512 KiB at most).";
  return null;
}

/**
 * A track page's "Upload karaoke file" (admins): an UltraStar `.txt` from this computer is saved
 * next to the track's audio and pointed at it, like a file from USDB.
 */
export default function KaraokeFileUpload(props: {
  itemId: number;
  /** A video from a site instead (`youtube:<id>`): the file is kept in MBL's data folder. */
  songKey?: string;
  onSaved?: () => void;
}) {
  let input: HTMLInputElement | undefined;
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  // A file waiting for "Replace it", because one is already next to the track.
  const [waiting, setWaiting] = createSignal<File | null>(null);

  const send = async (file: File, replace: boolean) => {
    setBusy(true);
    setError("");
    setNotice("");
    // The bytes as they are: the server reads UTF-8 or Windows-1252.
    const raw = {
      body: file as unknown as string,
      bodySerializer: (body: unknown) => body as BodyInit,
      headers: { "Content-Type": "text/plain" },
    };
    const result = props.songKey
      ? await client.POST("/api/v1/online/songs/{key}/karaoke/file", {
          params: { path: { key: props.songKey }, query: { replace } },
          ...raw,
        })
      : await client.POST("/api/v1/items/{id}/karaoke/file", {
          params: { path: { id: props.itemId }, query: { replace } },
          ...raw,
        });
    setBusy(false);
    if (result.response.status === 409 && !replace) {
      setWaiting(file);
      return;
    }
    setWaiting(null);
    if (!result.data) {
      setError(apiErrorMessage(result.error, "Could not save the karaoke file."));
      return;
    }
    setNotice(
      props.songKey
        ? `Saved the karaoke file for this video (${result.data.notes} notes).`
        : `Saved ${result.data.file} next to the track (${result.data.notes} notes).`,
    );
    props.onSaved?.();
  };

  const chosen = (file: File | undefined) => {
    if (input) input.value = "";
    if (!file) return;
    const problem = karaokeFileProblem(file);
    setNotice("");
    setWaiting(null);
    if (problem) {
      setError(problem);
      return;
    }
    void send(file, false);
  };

  return (
    <span style={{ display: "inline-grid", gap: "6px" }}>
      <Button variant="secondary" disabled={busy()} onClick={() => input?.click()}>
        {busy() ? "Saving…" : "Upload karaoke file"}
      </Button>
      <input
        ref={input}
        type="file"
        accept=".txt,text/plain"
        aria-label="UltraStar karaoke file"
        style={{ display: "none" }}
        onChange={(event) => chosen(event.currentTarget.files?.[0])}
      />
      <Show when={error()}>
        <small role="alert" style={{ color: "var(--danger-text)" }}>
          {error()}
        </small>
      </Show>
      <Show when={notice()}>
        <small role="status">{notice()}</small>
      </Show>
      <Show when={waiting()}>
        {(file) => (
          <span role="alert" style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
            <small>
              {props.songKey
                ? "This video already has a karaoke file."
                : "A karaoke file is already next to this track."}
            </small>
            <Button size="sm" disabled={busy()} onClick={() => void send(file(), true)}>
              Replace it
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setWaiting(null)}>
              Keep it
            </Button>
          </span>
        )}
      </Show>
    </span>
  );
}
