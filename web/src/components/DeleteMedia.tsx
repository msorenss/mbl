import { createSignal, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button, Dialog } from "./ui";

type Plan = components["schemas"]["DeletionPlan"];
type Result = components["schemas"]["DeletionResult"];

export function size(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

const reason = (value: unknown, fallback: string) =>
  (value as { error?: { message?: string } } | undefined)?.error?.message?.replace(
    /^conflict: /,
    "",
  ) || fallback;

const list = {
  margin: "0",
  padding: "8px 12px",
  "max-height": "200px",
  overflow: "auto",
  "font-size": "12px",
  "font-family": "var(--font-mono, monospace)",
  "background-color": "var(--surface-2, rgba(255,255,255,0.04))",
  "border-radius": "8px",
  "list-style": "none",
  "overflow-wrap": "anywhere",
} as const;

/** Admin: delete a film, show, season or episode from disk after a preview of what goes. */
export default function DeleteMedia(props: {
  itemId: number;
  title: string;
  /** `emptied` is true when seasons or a show left empty were removed too. */
  onDeleted: (result: Result, emptied: boolean) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [plan, setPlan] = createSignal<Plan | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [unmonitor, setUnmonitor] = createSignal(true);

  const openDialog = async () => {
    setOpen(true);
    setPlan(null);
    setError("");
    setUnmonitor(true);
    const res = await client.GET("/api/v1/items/{id}/deletion", {
      params: { path: { id: props.itemId } },
    });
    if (res.data) setPlan(res.data);
    else setError(reason(res, "Could not check what would be deleted."));
  };

  const remove = async () => {
    setBusy(true);
    setError("");
    try {
      const res = await client.DELETE("/api/v1/items/{id}", {
        params: {
          path: { id: props.itemId },
          query: { unmonitor: !!plan()?.downloadService && unmonitor() },
        },
      });
      if (res.data) {
        setOpen(false);
        props.onDeleted(res.data, res.data.items > (plan()?.items ?? 0));
      } else {
        setError(reason(res, "Could not delete."));
      }
    } finally {
      setBusy(false);
    }
  };

  const more = () => {
    const p = plan();
    return p ? p.fileCount - p.files.length : 0;
  };

  return (
    <>
      <Button size="md" variant="outline" onClick={() => void openDialog()}>
        Delete…
      </Button>
      <Dialog open={open()} onOpenChange={setOpen} title="Delete from disk">
        <div style={{ display: "grid", gap: "12px", "min-width": "0" }}>
          <strong>{props.title}</strong>
          <Show when={!plan() && !error()}>
            <div>Checking what would be deleted…</div>
          </Show>
          <Show when={plan()}>
            {(p) => (
              <Show when={!p().blocked} fallback={<div role="alert">{p().blocked}</div>}>
                <div>
                  {p().fileCount === 1
                    ? `This deletes 1 file (${size(p().bytes)}).`
                    : `This deletes ${p().fileCount} files (${size(p().bytes)}).`}
                </div>
                <div>
                  {p().items === 1
                    ? "1 entry is removed from the library."
                    : `${p().items} entries are removed from the library.`}
                </div>
                <Show when={p().folders.length > 0}>
                  <div>Whole folders:</div>
                  <ul style={list}>
                    <For each={p().folders}>{(folder) => <li>{folder}</li>}</For>
                  </ul>
                </Show>
                <div>Files:</div>
                <ul style={list}>
                  <For each={p().files}>{(file) => <li>{file}</li>}</For>
                  <Show when={more() > 0}>
                    <li>{`…and ${more()} more.`}</li>
                  </Show>
                </ul>
                <Show
                  when={p().downloadService}
                  fallback={
                    <div style={{ color: "var(--text-muted)", "font-size": "13px" }}>
                      If Sonarr or Radarr manages this title, stop monitoring it there first, or it
                      will be downloaded again.
                    </div>
                  }
                >
                  {(arr) => (
                    <label style={{ display: "flex", gap: "8px", "align-items": "flex-start" }}>
                      <input
                        type="checkbox"
                        checked={unmonitor()}
                        onChange={(e) => setUnmonitor(e.currentTarget.checked)}
                      />
                      <span>
                        {arr().scope === "movie"
                          ? "Also stop monitoring the film in Radarr, so it is not downloaded again."
                          : arr().scope === "show"
                            ? "Also stop monitoring the show in Sonarr, so it is not downloaded again."
                            : arr().scope === "season"
                              ? "Also stop monitoring this season in Sonarr, so it is not downloaded again."
                              : "Also stop monitoring this episode in Sonarr, so it is not downloaded again."}
                      </span>
                    </label>
                  )}
                </Show>
                <div style={{ "font-weight": "600" }}>This cannot be undone.</div>
              </Show>
            )}
          </Show>
          <Show when={error()}>
            <div role="alert" style={{ color: "var(--danger, #e5484d)" }}>
              {error()}
            </div>
          </Show>
          <div style={{ display: "flex", gap: "8px", "justify-content": "flex-end" }}>
            <Button variant="ghost" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button
              variant="danger"
              disabled={!plan() || !!plan()?.blocked || busy()}
              loading={busy()}
              onClick={() => void remove()}
            >
              Delete
            </Button>
          </div>
        </div>
      </Dialog>
    </>
  );
}
