import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { songName } from "./player/KaraokeHost";
import { Button, EmptyState, Select } from "./ui";

type ListSummary = components["schemas"]["KaraokeList"];
type ListDetail = components["schemas"]["KaraokeListDetail"];
type ListSong = components["schemas"]["KaraokeListSong"];
/** A song to add: a library track, or a video by its key (with its name when it is new). */
export type SongRef = { itemId?: number; songKey?: string; title?: string; artist?: string };

/** The account's karaoke lists, read again after a change. */
export async function loadLists(): Promise<ListSummary[]> {
  const res = await client.GET("/api/v1/karaoke/lists").catch(() => undefined);
  return Array.isArray(res?.data) ? res.data : [];
}

/**
 * Puts a song last in one of the account's lists, or in a new one: the list as it is then, or
 * why it did not work.
 */
export async function putInList(
  t: (text: string) => string,
  list: number | "new",
  song: SongRef,
): Promise<{ list?: ListSummary; problem?: string }> {
  let id = list;
  if (id === "new") {
    const made = await client
      .POST("/api/v1/karaoke/lists", { body: { name: t("My karaoke songs") } })
      .catch(() => undefined);
    if (!made?.data)
      return { problem: apiErrorMessage(made?.error, t("Could not make the list.")) };
    id = made.data.id;
  }
  const res = await client
    .POST("/api/v1/karaoke/lists/{id}/songs", { params: { path: { id } }, body: song })
    .catch(() => undefined);
  if (!res?.data) return { problem: apiErrorMessage(res?.error, t("Could not add the song.")) };
  return { list: res.data };
}

/**
 * "Add to list" for a song (karaoke K7 Y6c): the account's lists, or a new one named after
 * today's evening when there is none.
 */
export function AddToList(props: {
  /** The song, or how to find it; without an answer nothing is added. */
  song: SongRef | (() => Promise<SongRef | undefined>);
  lists: ListSummary[];
  onAdded: (list: ListSummary) => void;
}) {
  const { t } = useI18n();
  const [problem, setProblem] = createSignal("");
  const add = async (value: string) => {
    setProblem("");
    const song = typeof props.song === "function" ? await props.song() : props.song;
    if (!song) return;
    const added = await putInList(t, value === "new" ? "new" : Number(value), song);
    if (added.list) props.onAdded(added.list);
    else setProblem(added.problem ?? "");
  };
  return (
    <>
      <Select
        size="sm"
        aria-label={t("Add to list")}
        value=""
        onChange={(e) => {
          const value = e.currentTarget.value;
          e.currentTarget.value = "";
          if (value) void add(value);
        }}
        options={[
          { value: "", label: t("Add to list") },
          ...props.lists.map((l) => ({ value: String(l.id), label: l.name })),
          { value: "new", label: t("New list") },
        ]}
      />
      <Show when={problem()}>
        <small role="alert">{problem()}</small>
      </Show>
    </>
  );
}

/**
 * Karaoke lists (karaoke K7 Y6c): an account's songs for an evening, tracks and videos mixed,
 * in order. Each song can be sung from here; in a karaoke room a phone adds a whole list to
 * the room's song queue.
 */
export function KaraokeLists(props: { onSingVideo: (url: string, title: string) => void }) {
  const { t } = useI18n();
  const { playItem } = usePlayer();
  const [lists, { refetch }] = createResource(loadLists);
  const [open, setOpen] = createSignal<ListDetail>();
  const [name, setName] = createSignal("");
  const [error, setError] = createSignal("");

  const show = async (id: number) => {
    const res = await client
      .GET("/api/v1/karaoke/lists/{id}", { params: { path: { id } } })
      .catch(() => undefined);
    if (res?.data) setOpen(res.data);
    else setError(apiErrorMessage(res?.error, t("Could not open the list.")));
  };
  const create = async () => {
    const res = await client
      .POST("/api/v1/karaoke/lists", { body: { name: name().trim() } })
      .catch(() => undefined);
    if (!res?.data) {
      setError(apiErrorMessage(res?.error, t("Could not make the list.")));
      return;
    }
    setName("");
    setError("");
    setOpen(res.data);
    void refetch();
  };
  const remove = async (list: ListSummary) => {
    if (!window.confirm(t("Delete this karaoke list?"))) return;
    await client
      .DELETE("/api/v1/karaoke/lists/{id}", { params: { path: { id: list.id } } })
      .catch(() => undefined);
    if (open()?.id === list.id) setOpen(undefined);
    void refetch();
  };
  const changed = (detail?: ListDetail) => {
    if (detail) setOpen(detail);
    void refetch();
  };
  const takeOff = async (song: ListSong) => {
    const list = open();
    if (!list) return;
    const res = await client
      .DELETE("/api/v1/karaoke/lists/{id}/songs/{song}", {
        params: { path: { id: list.id, song: song.id } },
      })
      .catch(() => undefined);
    changed(res?.data);
  };
  const moveUp = async (index: number) => {
    const list = open();
    if (!list || index < 1) return;
    const ids = list.entries.map((s) => s.id);
    [ids[index - 1], ids[index]] = [ids[index], ids[index - 1]];
    const res = await client
      .PUT("/api/v1/karaoke/lists/{id}/order", {
        params: { path: { id: list.id } },
        body: { songs: ids },
      })
      .catch(() => undefined);
    changed(res?.data);
  };
  const sing = (song: ListSong) => {
    if (song.itemId != null)
      playItem({
        itemId: song.itemId,
        title: song.title,
        subtitle: song.artist ?? undefined,
        karaoke: true,
      });
    else if (song.url) props.onSingVideo(song.url, songName(song));
  };

  const row = {
    display: "flex",
    gap: "10px",
    "align-items": "center",
    padding: "10px 0",
    "border-bottom": "1px solid var(--border)",
  } as const;

  return (
    <section aria-label={t("Karaoke lists")}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (name().trim()) void create();
        }}
        style={{ display: "flex", gap: "10px", "flex-wrap": "wrap", "margin-bottom": "12px" }}
      >
        <input
          aria-label={t("Name of the new list")}
          placeholder={t("Name of the new list")}
          value={name()}
          maxlength={80}
          onInput={(e) => setName(e.currentTarget.value)}
          style={{
            flex: "1 1 220px",
            "min-width": "0",
            padding: "8px 10px",
            "border-radius": "var(--radius-md)",
            border: "1px solid var(--border)",
            background: "var(--bg-surface)",
            color: "var(--text-primary)",
            "font-size": "14px",
          }}
        />
        <Button size="sm" type="submit" disabled={!name().trim()}>
          {t("New list")}
        </Button>
      </form>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger, #f87171)" }}>
          {error()}
        </p>
      </Show>

      <Show
        when={open()}
        fallback={
          <Show
            when={(lists() ?? []).length > 0}
            fallback={
              <EmptyState
                title={t("Karaoke lists")}
                loading={lists.loading}
                text={t(
                  "Make a list for an evening and add songs to it from the song book. In a karaoke room, a phone puts a whole list in the room's queue.",
                )}
              />
            }
          >
            <ul style={{ margin: 0, padding: 0, "list-style": "none" }}>
              <For each={lists() ?? []}>
                {(list) => (
                  <li style={row}>
                    <div style={{ flex: "1 1 auto", "min-width": "0" }}>
                      <div style={{ "font-weight": "600", "overflow-wrap": "anywhere" }}>
                        {list.name}
                      </div>
                      <small style={{ color: "var(--text-secondary)" }}>
                        {t(`${list.songs} songs`)}
                      </small>
                    </div>
                    <Button size="sm" variant="secondary" onClick={() => void show(list.id)}>
                      {t("Open")}
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => void remove(list)}>
                      {t("Delete")}
                    </Button>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        }
      >
        {(list) => (
          <div>
            <div style={{ display: "flex", gap: "10px", "align-items": "center" }}>
              <Button size="sm" variant="ghost" onClick={() => setOpen(undefined)}>
                {t("All lists")}
              </Button>
              <strong style={{ "overflow-wrap": "anywhere" }}>{list().name}</strong>
            </div>
            <Show
              when={list().entries.length > 0}
              fallback={<p>{t("No songs yet. Add them from the song book.")}</p>}
            >
              <ol style={{ margin: "8px 0 0", padding: 0, "list-style": "none" }}>
                <For each={list().entries}>
                  {(song, index) => (
                    <li style={row}>
                      <span
                        style={{ flex: "1 1 auto", "min-width": "0", "overflow-wrap": "anywhere" }}
                      >
                        {[songName(song), song.songKey ? "YouTube" : undefined]
                          .filter(Boolean)
                          .join(" · ")}
                      </span>
                      <Button size="sm" onClick={() => sing(song)}>
                        {t("Sing")}
                      </Button>
                      <Show when={index() > 0}>
                        <Button
                          size="sm"
                          variant="ghost"
                          aria-label={t("Move up")}
                          onClick={() => void moveUp(index())}
                        >
                          ↑
                        </Button>
                      </Show>
                      <Button
                        size="sm"
                        variant="ghost"
                        aria-label={t("Take off the list")}
                        onClick={() => void takeOff(song)}
                      >
                        ✕
                      </Button>
                    </li>
                  )}
                </For>
              </ol>
            </Show>
          </div>
        )}
      </Show>
    </section>
  );
}
