import { A, useSearchParams } from "@solidjs/router";
import { createEffect, createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import {
  parseRules,
  rulesJson,
  type SmartRules,
  SmartRulesEditor,
} from "../components/SmartRulesEditor";
import { Button, Row } from "../components/ui";
import { useAuth } from "../context/AuthContext";
import { type PlayRequest, usePlayer } from "../context/PlayerContext";

type Entry = {
  id: number;
  name: string;
  itemCount: number;
  userId?: number;
  isPublic?: boolean;
  isSmart?: boolean;
  smartFilter?: string | null;
};
type Item = components["schemas"]["ItemDetail"];
type Hit = components["schemas"]["ItemSummary"];

/** Kinds that are containers rather than something to play. */
const NOT_PLAYABLE = new Set(["show", "season", "album", "artist", "photo", "collection"]);

/** A playable entry as something for the player's queue. */
export function playRequest(item: Item): PlayRequest | null {
  if (NOT_PLAYABLE.has(item.kind)) return null;
  return { itemId: item.id, initialStartMs: 0, title: item.title };
}

/** `list` with the entry at `index` moved one step `by` (-1 up, +1 down). */
export function moved<T>(list: T[], index: number, by: -1 | 1): T[] {
  const target = index + by;
  if (target < 0 || target >= list.length) return list;
  const next = [...list];
  [next[index], next[target]] = [next[target], next[index]];
  return next;
}

export default function Collections() {
  const { user } = useAuth();
  const player = usePlayer();
  // Offered once an administrator has set Spotify up.
  const [spotify] = createResource(async () => {
    const res = await client.GET("/api/v1/users/me/spotify").catch(() => undefined);
    return res?.data?.available === true;
  });
  // `?open=<id>` opens a collection, e.g. from a title page; `?playlist=<id>` a playlist.
  const [params] = useSearchParams();
  let opened = false;
  const [kind, setKind] = createSignal<"collections" | "playlists">(
    params.playlist ? "playlists" : "collections",
  );
  const [entries, setEntries] = createSignal<Entry[]>([]);
  const [selected, setSelected] = createSignal<Entry | null>(null);
  const [ids, setIds] = createSignal<number[]>([]);
  const [items, setItems] = createSignal<Item[]>([]);
  const [name, setName] = createSignal("");
  const [query, setQuery] = createSignal("");
  const [hits, setHits] = createSignal<Hit[]>([]);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  // A new smart list, or the rules of the open one.
  const [smart, setSmart] = createSignal(false);
  const [rules, setRules] = createSignal<SmartRules>({});
  let version = 0;
  const editable = () =>
    !!selected() &&
    (user()?.isAdmin || (kind() === "playlists" && selected()?.userId === user()?.id));
  /** Items can be added, removed and reordered by hand: not in a smart list. */
  const handPicked = () => editable() && !selected()?.isSmart;
  const showRules = () => (selected() ? !!selected()?.isSmart : smart());
  const run = async (action: () => Promise<void>) => {
    setError("");
    setBusy(true);
    try {
      await action();
    } catch {
      setError("The request failed. Please retry.");
    } finally {
      setBusy(false);
    }
  };
  const loadList = async () => {
    const current = kind();
    const result =
      current === "collections"
        ? await client.GET("/api/v1/collections")
        : await client.GET("/api/v1/playlists");
    if (result.error || !result.data) throw new Error();
    if (kind() === current) setEntries(result.data);
    const open = Number(current === "collections" ? params.open : params.playlist);
    const entry = opened ? undefined : result.data.find((e) => e.id === open);
    if (entry) {
      opened = true;
      void showEntry(entry);
    }
  };
  createEffect(() => {
    kind();
    version++;
    setSelected(null);
    setItems([]);
    setIds([]);
    setHits([]);
    setName("");
    void run(loadList);
  });
  const showEntry = (entry: Entry) =>
    run(async () => {
      const current = kind();
      const request = ++version;
      setSelected(entry);
      setName(entry.name);
      setRules(parseRules(entry.smartFilter));
      setItems([]);
      setHits([]);
      setIds([]);
      const result =
        current === "collections"
          ? await client.GET("/api/v1/collections/{id}/items", {
              params: { path: { id: entry.id } },
            })
          : await client.GET("/api/v1/playlists/{id}/items", {
              params: { path: { id: entry.id } },
            });
      if (result.error || !result.data) throw new Error();
      if (request !== version) return;
      setIds(result.data);
      await loadItemPage(result.data.slice(0, 50), request);
    });
  const loadItemPage = async (page: number[], request: number) => {
    const loaded: Item[] = [];
    for (const id of page) {
      const result = await client.GET("/api/v1/items/{id}", { params: { path: { id } } });
      if (request !== version) return;
      if (result.error || !result.data) throw new Error();
      loaded.push(result.data);
    }
    if (request === version) setItems((previous) => [...previous, ...loaded]);
  };
  const create = () =>
    run(async () => {
      if (!name().trim()) {
        setError("Enter a name.");
        return;
      }
      const smartFields = smart() ? { isSmart: true, smartFilter: rulesJson(rules()) } : {};
      const result =
        kind() === "collections"
          ? await client.POST("/api/v1/collections", {
              body: { name: name().trim(), ...smartFields },
            })
          : await client.POST("/api/v1/playlists", {
              body: { name: name().trim(), isPublic: false, ...smartFields },
            });
      if (result.error || !result.data) throw new Error();
      setName("");
      setSmart(false);
      setRules({});
      await loadList();
    });
  const rename = () =>
    run(async () => {
      const entry = selected();
      if (!entry || !name().trim()) return;
      const smartFilter = entry.isSmart ? rulesJson(rules()) : undefined;
      const result =
        kind() === "collections"
          ? await client.PATCH("/api/v1/collections/{id}", {
              params: { path: { id: entry.id } },
              body: { name: name().trim(), smartFilter },
            })
          : await client.PATCH("/api/v1/playlists/{id}", {
              params: { path: { id: entry.id } },
              body: { name: name().trim(), isPublic: entry.isPublic ?? false, smartFilter },
            });
      if (result.error) throw new Error();
      const updated = { ...entry, name: name().trim(), smartFilter: smartFilter ?? null };
      await loadList();
      if (entry.isSmart) await showEntry(updated);
      else setSelected(updated);
    });
  const remove = () =>
    run(async () => {
      const entry = selected();
      if (!entry || !confirm(`Delete '${entry.name}'? Media files will remain in the library.`))
        return;
      const result =
        kind() === "collections"
          ? await client.DELETE("/api/v1/collections/{id}", { params: { path: { id: entry.id } } })
          : await client.DELETE("/api/v1/playlists/{id}", { params: { path: { id: entry.id } } });
      if (result.error) throw new Error();
      version++;
      setSelected(null);
      setItems([]);
      setIds([]);
      setName("");
      await loadList();
    });
  const search = () =>
    run(async () => {
      const term = query().trim();
      if (!term) {
        setHits([]);
        return;
      }
      const result = await client.GET("/api/v1/search", { params: { query: { q: term } } });
      if (result.error || !result.data) throw new Error();
      setHits(result.data.flatMap((group) => group.items));
    });
  const membership = (itemId: number, add: boolean) =>
    run(async () => {
      const entry = selected();
      if (!entry) return;
      const params = { params: { path: { id: entry.id, itemId } } };
      const result =
        kind() === "collections"
          ? add
            ? await client.POST("/api/v1/collections/{id}/items/{itemId}", params)
            : await client.DELETE("/api/v1/collections/{id}/items/{itemId}", params)
          : add
            ? await client.POST("/api/v1/playlists/{id}/items/{itemId}", params)
            : await client.DELETE("/api/v1/playlists/{id}/items/{itemId}", params);
      if (result.error) throw new Error();
      await showEntry(entry);
      await loadList();
    });
  const queueable = () => items().flatMap((item) => playRequest(item) ?? []);
  /** Move an entry up or down; the server gets the whole new order. */
  const move = (index: number, by: -1 | 1) =>
    run(async () => {
      const entry = selected();
      if (!entry) return;
      const nextIds = moved(ids(), index, by);
      if (nextIds === ids()) return;
      const options = { params: { path: { id: entry.id } }, body: { itemIds: nextIds } };
      const result =
        kind() === "collections"
          ? await client.PUT("/api/v1/collections/{id}/order", options)
          : await client.PUT("/api/v1/playlists/{id}/order", options);
      if (result.error) throw new Error();
      setIds(nextIds);
      setItems((list) => moved(list, index, by));
    });
  return (
    <div class="mbl-page" style={{ display: "grid", gap: "20px", "max-width": "1000px" }}>
      <div
        style={{
          display: "flex",
          "align-items": "center",
          "justify-content": "space-between",
          "flex-wrap": "wrap",
          gap: "12px",
        }}
      >
        <h1 style={{ margin: 0 }}>Collections & playlists</h1>
        <label
          style={{
            display: "inline-flex",
            "align-items": "center",
            gap: "10px",
            "font-size": "var(--font-size-sm)",
            "font-weight": "var(--font-weight-semibold)",
            color: "var(--text-secondary)",
          }}
        >
          <span>View</span>
          <select
            disabled={busy()}
            value={kind()}
            onChange={(e) => setKind(e.currentTarget.value as "collections" | "playlists")}
          >
            <option value="collections">Collections</option>
            <option value="playlists">Playlists</option>
          </select>
        </label>
      </div>
      <Show when={kind() === "playlists" && spotify()}>
        <A href="/spotify" style={{ color: "var(--accent)" }}>
          From Spotify
        </A>
      </Show>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
      <Show when={busy()}>
        <p role="status">Loading…</p>
      </Show>
      <div class="mbl-card-section">
        <Row gap={2} wrap>
          <For
            each={entries()}
            fallback={<p style={{ margin: 0, color: "var(--text-muted)" }}>No entries yet.</p>}
          >
            {(entry) => (
              <Button
                variant={selected()?.id === entry.id ? "primary" : "secondary"}
                size="sm"
                disabled={busy()}
                onClick={() => showEntry(entry)}
              >
                {entry.isSmart ? `✦ ${entry.name}` : entry.name} ({entry.itemCount})
              </Button>
            )}
          </For>
        </Row>
      </div>
      <Show when={selected()}>
        {(entry) => (
          <section class="mbl-card-section">
            <div
              style={{
                display: "flex",
                "align-items": "center",
                "justify-content": "space-between",
                "flex-wrap": "wrap",
                gap: "10px",
                "margin-bottom": "12px",
              }}
            >
              <div>
                <h2 style={{ margin: 0, "font-size": "18px" }}>{entry().name}</h2>
                <Show when={entry().isSmart}>
                  <p style={{ margin: "4px 0 0", color: "var(--text-muted)", "font-size": "13px" }}>
                    Smart list: it fills itself from its rules.
                  </p>
                </Show>
              </div>
              <Show when={queueable().length > 0}>
                <Row gap={2}>
                  <Button size="sm" onClick={() => player.playQueue(queueable())}>
                    ▶ Play all
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      for (const request of queueable()) player.addToQueue(request);
                    }}
                  >
                    Add all to queue
                  </Button>
                </Row>
              </Show>
            </div>
            <Show when={handPicked() && items().length < ids().length && ids().length > 1}>
              <p style={{ margin: "0 0 8px", color: "var(--text-muted)", "font-size": "13px" }}>
                Load every item to change the order.
              </p>
            </Show>
            <For
              each={items()}
              fallback={<p style={{ color: "var(--text-muted)" }}>No items loaded.</p>}
            >
              {(item, index) => (
                <div
                  style={{
                    display: "flex",
                    "align-items": "center",
                    "justify-content": "space-between",
                    gap: "12px",
                    padding: "10px 0",
                    "border-bottom": "1px solid var(--border)",
                  }}
                >
                  <A
                    href={`/item/${item.id}`}
                    style={{ "font-weight": "var(--font-weight-medium)", color: "var(--accent)" }}
                  >
                    {item.title}
                  </A>
                  <div style={{ display: "flex", gap: "6px", "align-items": "center" }}>
                    <Show when={playRequest(item)}>
                      {(request) => (
                        <Button
                          size="sm"
                          variant="secondary"
                          aria-label={`Add ${item.title} to the queue`}
                          onClick={() => player.addToQueue(request())}
                        >
                          + Queue
                        </Button>
                      )}
                    </Show>
                    <Show
                      when={handPicked() && items().length === ids().length && ids().length > 1}
                    >
                      <Button
                        size="sm"
                        variant="ghost"
                        aria-label={`Move ${item.title} up`}
                        disabled={busy() || index() === 0}
                        onClick={() => move(index(), -1)}
                      >
                        ↑
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        aria-label={`Move ${item.title} down`}
                        disabled={busy() || index() === ids().length - 1}
                        onClick={() => move(index(), 1)}
                      >
                        ↓
                      </Button>
                    </Show>
                    <Show when={handPicked()}>
                      <Button
                        variant="danger"
                        size="sm"
                        disabled={busy()}
                        onClick={() => membership(item.id, false)}
                      >
                        Remove
                      </Button>
                    </Show>
                  </div>
                </div>
              )}
            </For>
            <Show when={items().length < ids().length}>
              <div style={{ "margin-top": "12px" }}>
                <Button
                  variant="secondary"
                  disabled={busy()}
                  onClick={() =>
                    run(() =>
                      loadItemPage(ids().slice(items().length, items().length + 50), version),
                    )
                  }
                >
                  Load more items
                </Button>
              </div>
            </Show>
          </section>
        )}
      </Show>
      <Show when={editable() || (!selected() && (kind() === "playlists" || user()?.isAdmin))}>
        <form
          class="mbl-card-section"
          style={{
            display: "flex",
            "align-items": "flex-end",
            "flex-wrap": "wrap",
            gap: "10px",
          }}
          onSubmit={(e) => {
            e.preventDefault();
            void (selected() ? rename() : create());
          }}
        >
          <label
            style={{
              display: "flex",
              "flex-direction": "column",
              gap: "6px",
              flex: "1 1 220px",
              "font-size": "var(--font-size-xs)",
              "font-weight": "var(--font-weight-semibold)",
              color: "var(--text-secondary)",
            }}
          >
            <span>Name</span>
            <input
              required
              maxlength={200}
              value={name()}
              onInput={(e) => setName(e.currentTarget.value)}
            />
          </label>
          <Show when={!selected()}>
            <label style={{ display: "inline-flex", "align-items": "center", gap: "6px" }}>
              <input
                type="checkbox"
                checked={smart()}
                onChange={(e) => setSmart(e.currentTarget.checked)}
              />
              <span>Smart (fills itself from rules)</span>
            </label>
          </Show>
          <Button type="submit" disabled={busy()}>
            {selected() ? (selected()?.isSmart ? "Save" : "Rename") : "Create"}
          </Button>
          <Show when={selected()}>
            <Button variant="danger" disabled={busy()} onClick={remove}>
              Delete
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                version++;
                setSelected(null);
                setName("");
                setRules({});
              }}
            >
              New entry
            </Button>
          </Show>
          <Show when={showRules()}>
            <div style={{ "flex-basis": "100%" }}>
              <SmartRulesEditor value={rules()} onChange={setRules} disabled={busy()} />
            </div>
          </Show>
        </form>
      </Show>
      <Show when={handPicked()}>
        <div class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
          <form
            style={{
              display: "flex",
              "align-items": "flex-end",
              "flex-wrap": "wrap",
              gap: "10px",
            }}
            onSubmit={(e) => {
              e.preventDefault();
              void search();
            }}
          >
            <label
              style={{
                display: "flex",
                "flex-direction": "column",
                gap: "6px",
                flex: "1 1 220px",
                "font-size": "var(--font-size-xs)",
                "font-weight": "var(--font-weight-semibold)",
                color: "var(--text-secondary)",
              }}
            >
              <span>Find media</span>
              <input
                value={query()}
                maxlength={200}
                onInput={(e) => setQuery(e.currentTarget.value)}
              />
            </label>
            <Button type="submit" variant="secondary" disabled={busy()}>
              Search
            </Button>
          </form>
          <For each={hits()}>
            {(hit) => (
              <div
                style={{
                  display: "flex",
                  "align-items": "center",
                  "justify-content": "space-between",
                  gap: "10px",
                  padding: "8px 0",
                  "border-top": "1px solid var(--border)",
                }}
              >
                <span>{hit.title}</span>
                <Button
                  size="sm"
                  disabled={busy() || ids().includes(hit.id)}
                  onClick={() => membership(hit.id, true)}
                >
                  Add
                </Button>
              </div>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}
