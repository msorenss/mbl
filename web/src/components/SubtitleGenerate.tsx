import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useTheme } from "../context/ThemeContext";
import { LANGUAGES, reason } from "./SubtitleSearch";
import { Button, Dialog } from "./ui";

type Generation = components["schemas"]["SubtitleGeneration"];

/**
 * Make subtitles for a film or episode with Whisper on the server, from what is said in it.
 * The work goes on on the server when the dialog closes; reopening shows how far it got.
 */
export default function SubtitleGenerate(props: {
  itemId: number;
  title: string;
  onClose: () => void;
  onDone?: () => void;
}) {
  const { locale } = useTheme();
  const start = LANGUAGES.some((l) => l.code === locale()) ? locale() : "en";
  const [language, setLanguage] = createSignal<string>(start);
  const [job, setJob] = createSignal<Generation | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  let timer: number | undefined;
  let reported = false;

  const poll = async () => {
    const result = await client.GET("/api/v1/items/{id}/subtitles/generate", {
      params: { path: { id: props.itemId } },
    });
    if (!result.data) return;
    setJob(result.data);
    if (result.data.state === "running") {
      timer = window.setTimeout(() => void poll(), 2000);
    } else if (result.data.state === "done" && !reported) {
      reported = true;
      props.onDone?.();
    }
  };
  onMount(() => void poll());
  onCleanup(() => window.clearTimeout(timer));

  const generate = async () => {
    setBusy(true);
    setError("");
    reported = false;
    try {
      const result = await client.POST("/api/v1/items/{id}/subtitles/generate", {
        params: { path: { id: props.itemId } },
        body: { language: language() },
      });
      if (!result.data) throw new Error(reason(result.error, "Could not start Whisper."));
      setJob(result.data);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void poll(), 1000);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not start Whisper.");
    } finally {
      setBusy(false);
    }
  };

  const cancel = async () => {
    setBusy(true);
    try {
      await client.DELETE("/api/v1/items/{id}/subtitles/generate", {
        params: { path: { id: props.itemId } },
      });
      await poll();
    } finally {
      setBusy(false);
    }
  };

  const running = () => job()?.state === "running";

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) props.onClose();
      }}
      title="Make subtitles with Whisper"
      description={`Whisper listens to ${props.title} on the server and writes what is said as a subtitle track. It can take a while; you can close this and come back.`}
    >
      <div style={{ display: "flex", "flex-direction": "column", gap: "12px" }}>
        <div style={{ display: "flex", gap: "8px", "align-items": "center", "flex-wrap": "wrap" }}>
          <label>
            Spoken language{" "}
            <select
              value={language()}
              disabled={running()}
              onChange={(e) => setLanguage(e.currentTarget.value)}
            >
              <For each={LANGUAGES}>
                {(l) => (
                  <option value={l.code} selected={language() === l.code}>
                    {l.label}
                  </option>
                )}
              </For>
            </select>
          </label>
          <Show
            when={running()}
            fallback={
              <Button onClick={() => void generate()} disabled={busy()}>
                Make subtitles
              </Button>
            }
          >
            <Button variant="danger" onClick={() => void cancel()} disabled={busy()}>
              Stop
            </Button>
          </Show>
        </div>
        <Show when={error()}>
          <p role="alert" style={{ margin: 0, color: "var(--danger)" }}>
            {error()}
          </p>
        </Show>
        <Show when={job()}>
          {(current) => (
            <div style={{ display: "flex", "flex-direction": "column", gap: "6px" }}>
              <Show when={current().state === "running"}>
                <progress value={current().progress} max={1} style={{ width: "100%" }} />
                <p role="status" style={{ margin: 0, "font-size": "13px" }}>
                  {`${Math.round(current().progress * 100)}% · ${current().cues} lines so far`}
                </p>
              </Show>
              <Show when={current().state === "done"}>
                <p role="status" style={{ margin: 0, color: "var(--success)" }}>
                  {`Done: ${current().cues} lines saved as ${current().fileName ?? "a subtitle file"}.`}
                </p>
              </Show>
              <Show when={current().state === "failed"}>
                <p role="alert" style={{ margin: 0, color: "var(--danger)" }}>
                  {current().error ?? "Whisper stopped with an error."}
                </p>
              </Show>
              <Show when={current().state === "cancelled"}>
                <p style={{ margin: 0 }}>Stopped. Nothing was saved.</p>
              </Show>
              <p style={{ margin: 0, "font-size": "12px", color: "var(--text-secondary)" }}>
                {`Engine: ${current().engine}`}
              </p>
            </div>
          )}
        </Show>
      </div>
    </Dialog>
  );
}
