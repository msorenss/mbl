import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button } from "./ui";

type Group = components["schemas"]["EpisodeGroup"];

const KIND_NAMES: Record<string, string> = {
  absolute: "Absolute",
  dvd: "DVD",
  digital: "Digital",
  storyArc: "Story arc",
  production: "Production",
  tv: "TV",
  aired: "Original air date",
};

/** The orders offered: the three built in, then every group TMDB has for the series. */
export function orderOptions(groups: Group[]): { value: string; label: string }[] {
  return [
    { value: "aired", label: "As aired (TMDB's seasons)" },
    { value: "absolute", label: "Absolute numbering" },
    { value: "dvd", label: "DVD order" },
    ...groups.map((g) => ({
      value: g.id,
      label: `${g.name} (${KIND_NAMES[g.kind] ?? g.kind} · ${g.seasons} seasons · ${g.episodes} episodes)`,
    })),
  ];
}

/** Choose how a series' files are numbered; its episodes are matched again afterwards. */
export default function EpisodeOrderPicker(props: { itemId: number }) {
  const [saving, setSaving] = createSignal(false);
  const [message, setMessage] = createSignal("");
  const [orders, { mutate }] = createResource(
    () => props.itemId,
    async (id) => {
      const { data, error } = await client.GET("/api/v1/items/{id}/episode-order", {
        params: { path: { id } },
      });
      if (error || !data) throw new Error("episode orders");
      return data;
    },
  );
  const [choice, setChoice] = createSignal<string | null>(null);
  const selected = () => choice() ?? orders()?.current ?? "aired";

  const save = async () => {
    setSaving(true);
    setMessage("");
    const { data, error } = await client.PUT("/api/v1/items/{id}/episode-order", {
      params: { path: { id: props.itemId } },
      body: { order: selected() },
    });
    setSaving(false);
    if (error || !data) {
      setMessage("The episode order could not be saved.");
      return;
    }
    mutate(data);
    setMessage("Saved. The episodes are being matched again.");
  };

  return (
    <div style={{ display: "grid", gap: "10px" }}>
      <p style={{ margin: 0, "font-size": "13px", color: "var(--text-secondary)" }}>
        Your files keep their numbers. The order says what they mean, so titles, descriptions and
        pictures come from the right episodes.
      </p>
      <Show when={orders.error}>
        <p role="alert" style={{ margin: 0 }}>
          The episode orders could not be loaded.
        </p>
      </Show>
      <Show when={orders() && !orders()?.tmdb}>
        <p style={{ margin: 0, "font-size": "13px" }}>
          TMDB's other orders appear here once the series is matched and a TMDB key is set.
        </p>
      </Show>
      <label style={{ display: "grid", gap: "4px", "font-size": "13px" }}>
        Episode order
        <select value={selected()} onChange={(e) => setChoice(e.currentTarget.value)}>
          <For each={orderOptions(orders()?.groups ?? [])}>
            {(o) => <option value={o.value}>{o.label}</option>}
          </For>
        </select>
      </label>
      <div>
        <Button size="sm" disabled={saving() || !orders()} onClick={save}>
          Save
        </Button>
      </div>
      <Show when={message()}>
        <p role="status" style={{ margin: 0 }}>
          {message()}
        </p>
      </Show>
    </div>
  );
}
