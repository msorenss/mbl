import { createSignal, For, onCleanup, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { formatClock } from "../utils/time";

type Entry = components["schemas"]["ServerLogEntry"];

/** How often the open log asks for new events. */
const POLL_MS = 3000;

/** One log line: when, which model, what it said, how long it took and where in the film. */
export function npuLine(entry: Entry) {
  const d = entry.details ?? {};
  const time = new Date(entry.timestampMs).toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
  const facts = [
    d.npu_model ?? d.model ?? d.engine ?? d.component,
    d.position_ms ? `at ${formatClock(Number(d.position_ms))}` : null,
    d.took_ms ? `${(Number(d.took_ms) / 1000).toFixed(1)} s` : null,
  ].filter(Boolean);
  return {
    time,
    facts: facts.join(" · "),
    text: d.npu_text ?? d.text ?? d.error ?? d.reason ?? null,
  };
}

/**
 * The NPU's own log, and the AI engines' (Ollama, ONNX Runtime, whisper.cpp) that stand in for
 * it on a server without one (`ai`): what YOLO saw, what the vision model said, what Whisper heard, and when
 * models loaded or failed. Read only while open.
 */
export default function NpuLog(props: { ai?: boolean }) {
  const [entries, setEntries] = createSignal<Entry[]>([]);
  const [failed, setFailed] = createSignal(false);
  let timer: ReturnType<typeof setInterval> | undefined;

  const load = async () => {
    if (document.hidden) return;
    try {
      const res = await client.GET("/api/v1/system/logs", { params: { query: { kind: "npu" } } });
      if (!res.data) throw new Error();
      setEntries(res.data as Entry[]);
      setFailed(false);
    } catch {
      setFailed(true);
    }
  };
  const stop = () => {
    if (timer) clearInterval(timer);
    timer = undefined;
  };
  onCleanup(stop);

  return (
    <details
      style={{ margin: "0 0 12px" }}
      onToggle={(e) => {
        if ((e.currentTarget as HTMLDetailsElement).open) {
          void load();
          timer = setInterval(() => void load(), POLL_MS);
        } else {
          stop();
        }
      }}
    >
      <summary style={{ cursor: "pointer", "font-weight": "600" }}>
        {props.ai ? "AI log" : "NPU log"}
      </summary>
      <p style={{ margin: "6px 0", "font-size": "13px", color: "var(--text-secondary)" }}>
        {props.ai
          ? "What the AI engines saw, said and heard, and why they failed, newest first. Updates every few seconds while open."
          : "What the NPU's models saw, said and heard, newest first. Updates every few seconds while open."}
      </p>
      <Show when={failed()}>
        <p role="alert" style={{ "font-size": "13px", color: "var(--danger-text)" }}>
          {props.ai ? "Could not read the AI log." : "Could not read the NPU log."}
        </p>
      </Show>
      <Show
        when={entries().length > 0}
        fallback={
          <p style={{ "font-size": "13px", color: "var(--text-muted)" }}>
            Nothing yet. Play something with the companion on, or use Talk in a chat.
          </p>
        }
      >
        <ol
          aria-live="polite"
          style={{
            margin: 0,
            padding: 0,
            "list-style": "none",
            "max-height": "360px",
            "overflow-y": "auto",
            display: "grid",
            gap: "6px",
            "font-size": "13px",
          }}
        >
          <For each={entries()}>
            {(entry) => {
              const line = npuLine(entry);
              const problem = entry.level === "warn" || entry.level === "error";
              return (
                <li
                  style={{
                    padding: "6px 8px",
                    "border-radius": "var(--radius-sm)",
                    background: "var(--bg-surface)",
                    "border-left": `3px solid ${problem ? "var(--danger)" : "var(--accent)"}`,
                  }}
                >
                  <div style={{ color: "var(--text-muted)" }}>
                    {line.time} · {entry.message}
                    <Show when={line.facts}> · {line.facts}</Show>
                  </div>
                  <Show when={line.text}>
                    <div style={{ color: problem ? "var(--danger-text)" : "var(--text-primary)" }}>
                      {line.text}
                    </div>
                  </Show>
                </li>
              );
            }}
          </For>
        </ol>
      </Show>
    </details>
  );
}
