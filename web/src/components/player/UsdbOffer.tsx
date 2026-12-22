import { createSignal, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import { Button } from "../ui";

/** The USDB song a video was started from, in USDB's lists. */
export interface UsdbFile {
  id: number;
  name: string;
  edition?: string | null;
  onSaved: () => void;
}

/**
 * Asks an admin whether the video started from USDB's lists should get that song's karaoke
 * file. Nothing is saved without a press, and a file the video has is replaced only after a
 * second one.
 */
export default function UsdbOffer(props: { songKey: string; file: UsdbFile; onSaved: () => void }) {
  const [open, setOpen] = createSignal(true);
  const [replacing, setReplacing] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const use = async (replace: boolean) => {
    setBusy(true);
    setError("");
    const result = await client
      .POST("/api/v1/online/songs/{key}/karaoke/usdb", {
        params: { path: { key: props.songKey } },
        body: { songId: props.file.id, replace },
      })
      .catch(() => undefined);
    setBusy(false);
    if (result?.response.status === 409 && !replace) {
      setReplacing(true);
      return;
    }
    if (!result?.data) {
      setError(apiErrorMessage(result?.error, "Could not save the karaoke file."));
      return;
    }
    setOpen(false);
    props.file.onSaved();
    props.onSaved();
  };
  return (
    <Show when={open()}>
      <div class="mbl-usdb-offer" role="status">
        <div>
          <Show
            when={replacing()}
            fallback={
              <p>
                Use USDB's karaoke file for this video? It gives lyrics, notes and points, for
                everyone on the server.
              </p>
            }
          >
            <p>This video already has a karaoke file.</p>
          </Show>
          <small>{[props.file.name, props.file.edition].filter(Boolean).join(" · ")}</small>
          <Show when={error()}>
            <p role="alert">{error()}</p>
          </Show>
        </div>
        <Button size="sm" disabled={busy()} onClick={() => void use(replacing())}>
          {replacing() ? "Replace it" : "Use this file"}
        </Button>
        <Button size="sm" variant="ghost" disabled={busy()} onClick={() => setOpen(false)}>
          {replacing() ? "Keep it" : "Not now"}
        </Button>
      </div>
    </Show>
  );
}
