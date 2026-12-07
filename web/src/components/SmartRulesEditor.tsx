import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";

/** Rules as the server stores them; every field may be left out. */
export type SmartRules = Partial<components["schemas"]["SmartRules"]>;
type Kind = NonNullable<SmartRules["kinds"]>[number];
type Library = { id: number; name: string; kind: string };

/** Comma-separated text as a clean list. */
export function splitList(text: string): string[] {
  return [
    ...new Set(
      text
        .split(",")
        .map((v) => v.trim())
        .filter(Boolean),
    ),
  ];
}

/** Rules as stored JSON, without empty fields. */
export function rulesJson(rules: SmartRules): string {
  const clean: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(rules)) {
    if (value === undefined || value === null || value === "") continue;
    if (Array.isArray(value) && value.length === 0) continue;
    clean[key] = value;
  }
  return JSON.stringify(clean);
}

/** Stored JSON as rules; broken or missing JSON gives no rules. */
export function parseRules(json: string | null | undefined): SmartRules {
  if (!json) return {};
  try {
    const value = JSON.parse(json);
    return value && typeof value === "object" ? (value as SmartRules) : {};
  } catch {
    return {};
  }
}

const KINDS: { value: Kind; label: string }[] = [
  { value: "movie", label: "Films" },
  { value: "show", label: "Shows" },
  { value: "episode", label: "Episodes" },
];

/**
 * Rules for a smart collection, playlist or virtual channel. `forChannel` leaves out what
 * belongs to one viewer (watched, own rating), since a channel is the same for everyone.
 */
export function SmartRulesEditor(props: {
  value: SmartRules;
  onChange: (rules: SmartRules) => void;
  forChannel?: boolean;
  disabled?: boolean;
}) {
  const [libraries, setLibraries] = createSignal<Library[]>([]);
  const set = (patch: Partial<SmartRules>) => props.onChange({ ...props.value, ...patch });
  const num = (text: string) => (text.trim() === "" ? undefined : Number(text));
  onMount(async () => {
    try {
      const res = await client.GET("/api/v1/libraries");
      if (Array.isArray(res.data))
        setLibraries(
          (res.data as Library[]).filter((l) => l.kind !== "photo" && l.kind !== "music"),
        );
    } catch {
      setLibraries([]);
    }
  });
  const toggle = <T,>(list: T[] | undefined, item: T, on: boolean) => {
    const rest = (list ?? []).filter((v) => v !== item);
    return on ? [...rest, item] : rest;
  };
  const field = {
    display: "flex",
    "flex-direction": "column",
    gap: "4px",
    "font-size": "var(--font-size-xs)",
    "font-weight": "var(--font-weight-semibold)",
    color: "var(--text-secondary)",
  } as const;
  return (
    <fieldset
      disabled={props.disabled}
      style={{
        display: "grid",
        "grid-template-columns": "repeat(auto-fill, minmax(200px, 1fr))",
        gap: "12px",
        border: "1px solid var(--border)",
        "border-radius": "var(--radius-md)",
        padding: "12px",
        margin: 0,
      }}
    >
      <legend>Rules</legend>
      <Show when={libraries().length > 0}>
        <div style={field}>
          <span>Libraries (none ticked: all)</span>
          <For each={libraries()}>
            {(lib) => (
              <label style={{ display: "flex", gap: "6px", "font-weight": "normal" }}>
                <input
                  type="checkbox"
                  checked={(props.value.libraryIds ?? []).includes(lib.id)}
                  onChange={(e) =>
                    set({
                      libraryIds: toggle(props.value.libraryIds, lib.id, e.currentTarget.checked),
                    })
                  }
                />
                {lib.name}
              </label>
            )}
          </For>
        </div>
      </Show>
      <div style={field}>
        <span>Kinds (none ticked: films and shows)</span>
        <For each={KINDS}>
          {(kind) => (
            <label style={{ display: "flex", gap: "6px", "font-weight": "normal" }}>
              <input
                type="checkbox"
                checked={(props.value.kinds ?? []).includes(kind.value)}
                onChange={(e) =>
                  set({ kinds: toggle(props.value.kinds, kind.value, e.currentTarget.checked) })
                }
              />
              {kind.label}
            </label>
          )}
        </For>
      </div>
      <label style={field}>
        <span>Genres (any of, comma-separated)</span>
        <input
          value={(props.value.genres ?? []).join(", ")}
          placeholder="Drama, Comedy"
          onChange={(e) => set({ genres: splitList(e.currentTarget.value) })}
        />
      </label>
      <label style={field}>
        <span>Not these genres</span>
        <input
          value={(props.value.excludeGenres ?? []).join(", ")}
          onChange={(e) => set({ excludeGenres: splitList(e.currentTarget.value) })}
        />
      </label>
      <label style={field}>
        <span>From year</span>
        <input
          type="number"
          min="1800"
          max="3000"
          value={props.value.yearFrom ?? ""}
          onChange={(e) => set({ yearFrom: num(e.currentTarget.value) })}
        />
      </label>
      <label style={field}>
        <span>To year</span>
        <input
          type="number"
          min="1800"
          max="3000"
          value={props.value.yearTo ?? ""}
          onChange={(e) => set({ yearTo: num(e.currentTarget.value) })}
        />
      </label>
      <label style={field}>
        <span>Rating at least (0–10)</span>
        <input
          type="number"
          min="0"
          max="10"
          step="0.5"
          value={props.value.minRating ?? ""}
          onChange={(e) => set({ minRating: num(e.currentTarget.value) })}
        />
      </label>
      <label style={field}>
        <span>Added in the last days</span>
        <input
          type="number"
          min="1"
          value={props.value.addedWithinDays ?? ""}
          onChange={(e) => set({ addedWithinDays: num(e.currentTarget.value) })}
        />
      </label>
      <label style={field}>
        <span>Title contains</span>
        <input
          value={props.value.titleContains ?? ""}
          maxlength={100}
          onChange={(e) => set({ titleContains: e.currentTarget.value.trim() || undefined })}
        />
      </label>
      <Show when={!props.forChannel}>
        <label style={field}>
          <span>Watched</span>
          <select
            value={props.value.watched ?? ""}
            onChange={(e) =>
              set({
                watched: (e.currentTarget.value || undefined) as SmartRules["watched"],
              })
            }
          >
            <option value="">Any</option>
            <option value="unwatched">Not watched</option>
            <option value="in_progress">Started</option>
            <option value="watched">Watched</option>
          </select>
        </label>
      </Show>
      <label style={field}>
        <span>Order</span>
        <select
          value={props.value.sort ?? "added_desc"}
          onChange={(e) => set({ sort: e.currentTarget.value as SmartRules["sort"] })}
        >
          <option value="added_desc">Newest in the library</option>
          <option value="title">Title</option>
          <option value="year_desc">Newest first</option>
          <option value="year_asc">Oldest first</option>
          <option value="rating_desc">Highest rated</option>
          <option value="episode">Show, season and episode</option>
        </select>
      </label>
      <label style={field}>
        <span>At most (titles)</span>
        <input
          type="number"
          min="1"
          max="500"
          value={props.value.limit ?? ""}
          placeholder={props.forChannel ? "500" : "100"}
          onChange={(e) => set({ limit: num(e.currentTarget.value) })}
        />
      </label>
    </fieldset>
  );
}
