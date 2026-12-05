import { For, Show } from "solid-js";
import type { components } from "../api/schema";

type Extra = components["schemas"]["ExtraLink"];

/** Group headings in the order they are shown. */
const GROUPS: [string, string][] = [
  ["trailer", "Trailers"],
  ["featurette", "Featurettes"],
  ["behindthescenes", "Behind the scenes"],
  ["deletedscene", "Deleted scenes"],
  ["interview", "Interviews"],
  ["scene", "Scenes"],
  ["short", "Shorts"],
  ["other", "Other extras"],
];

export function duration(ms: number | null | undefined): string {
  if (!ms || ms <= 0) return "";
  const seconds = Math.round(ms / 1000);
  const minutes = Math.floor(seconds / 60);
  if (minutes >= 60) return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
  return `${minutes}:${String(seconds % 60).padStart(2, "0")}`;
}

/** A film's extras grouped by kind (trailers, featurettes, deleted scenes, …), each playable. */
export default function ExtrasList(props: { extras: Extra[]; onPlay: (extra: Extra) => void }) {
  const groups = () =>
    GROUPS.map(([kind, label]) => ({
      label,
      items: props.extras.filter(
        (e) => e.kind === kind || (kind === "other" && !GROUPS.some(([k]) => k === e.kind)),
      ),
    })).filter((g) => g.items.length > 0);

  return (
    <section aria-labelledby="extras-heading" style={{ "margin-bottom": "var(--space-6)" }}>
      <h3
        id="extras-heading"
        style={{
          margin: "0 0 8px",
          "font-size": "var(--font-size-md)",
          "font-weight": "var(--font-weight-bold)",
        }}
      >
        Extras
      </h3>
      <div style={{ display: "grid", gap: "var(--space-4)" }}>
        <For each={groups()}>
          {(group) => (
            <div>
              <div
                style={{
                  "font-size": "var(--font-size-xs)",
                  "font-weight": "var(--font-weight-semibold)",
                  color: "var(--text-secondary)",
                  "margin-bottom": "6px",
                }}
              >
                {group.label}
              </div>
              <ul
                style={{
                  margin: 0,
                  padding: 0,
                  "list-style": "none",
                  display: "grid",
                  gap: "4px",
                }}
              >
                <For each={group.items}>
                  {(extra) => (
                    <li>
                      <button
                        type="button"
                        class="mbl-extra-row"
                        onClick={() => props.onPlay(extra)}
                        style={{
                          display: "flex",
                          "align-items": "center",
                          gap: "10px",
                          width: "100%",
                          "text-align": "left",
                          padding: "8px 10px",
                          border: "1px solid var(--border-subtle, rgba(255,255,255,0.08))",
                          "border-radius": "8px",
                          background: "transparent",
                          color: "inherit",
                          cursor: "pointer",
                        }}
                      >
                        <span aria-hidden="true">▶</span>
                        <span style={{ flex: "1", "min-width": "0", "overflow-wrap": "anywhere" }}>
                          {extra.title}
                        </span>
                        <Show when={duration(extra.durationMs)}>
                          <span style={{ color: "var(--text-secondary)", "font-size": "12px" }}>
                            {duration(extra.durationMs)}
                          </span>
                        </Show>
                      </button>
                    </li>
                  )}
                </For>
              </ul>
            </div>
          )}
        </For>
      </div>
    </section>
  );
}
