import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import type { KaraokeRoom } from "../utils/karaokeRoom";
import { matches } from "./KaraokeBook";
import { SongQueue, songName } from "./player/KaraokeHost";
import { Button, Select } from "./ui";

type BookSong = components["schemas"]["BookSong"];

/** Results shown at most while searching the song book. */
const SHOWN = 20;

/**
 * A room member's songs (karaoke K7 Y6c): the room's song queue, a search over the song book
 * to add a song, and one of their karaoke lists to add at once. For members with an account
 * (guests have no song book).
 */
export function KaraokeSongPicker(props: {
  room: KaraokeRoom;
  me?: string;
  send: (
    message:
      | { type: "addSong"; itemId?: number; songKey?: string }
      | { type: "addList"; listId: number }
      | { type: "removeSong"; id: number },
  ) => void;
}) {
  const { t } = useI18n();
  const [open, setOpen] = createSignal(false);
  const [query, setQuery] = createSignal("");
  const [added, setAdded] = createSignal("");
  const [book] = createResource(open, async () => {
    const res = await client.GET("/api/v1/karaoke/book").catch(() => undefined);
    return res?.data?.songs ?? [];
  });
  const [lists] = createResource(async () => {
    const res = await client.GET("/api/v1/karaoke/lists").catch(() => undefined);
    return Array.isArray(res?.data) ? res.data : [];
  });
  const found = () => {
    const q = query().trim();
    if (!q) return [];
    return (book() ?? []).filter((song) => matches(song, q)).slice(0, SHOWN);
  };
  const add = (song: BookSong) => {
    if (song.kind === "video" && song.songKey)
      props.send({ type: "addSong", songKey: song.songKey });
    else if (song.itemId != null) props.send({ type: "addSong", itemId: song.itemId });
    setAdded(songName(song));
  };

  return (
    <section aria-label={t("Songs")} style={{ display: "grid", gap: "8px", "margin-top": "12px" }}>
      <SongQueue
        room={props.room}
        me={props.me}
        onRemove={(id) => props.send({ type: "removeSong", id })}
      />
      <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap", "align-items": "center" }}>
        <Button
          size="sm"
          variant={open() ? "primary" : "secondary"}
          onClick={() => setOpen(!open())}
        >
          {t("Add a song")}
        </Button>
        <Show when={(lists() ?? []).length > 0}>
          <Select
            size="sm"
            aria-label={t("Add a karaoke list")}
            value=""
            onChange={(e) => {
              const id = Number(e.currentTarget.value);
              e.currentTarget.value = "";
              if (!id) return;
              props.send({ type: "addList", listId: id });
              setAdded(lists()?.find((l) => l.id === id)?.name ?? "");
            }}
            options={[
              { value: "", label: t("Add a karaoke list") },
              ...(lists() ?? []).map((l) => ({ value: String(l.id), label: l.name })),
            ]}
          />
        </Show>
      </div>
      <Show when={added()}>
        <p role="status" style={{ margin: 0, "font-size": "13px" }}>
          {t("Added to the queue:")} {added()}
        </p>
      </Show>
      <Show when={open()}>
        <input
          type="search"
          aria-label={t("Search the song book")}
          placeholder={t("Search the song book")}
          value={query()}
          maxlength={120}
          onInput={(e) => setQuery(e.currentTarget.value)}
          style={{
            padding: "8px 10px",
            "border-radius": "var(--radius-md)",
            border: "1px solid var(--border)",
            background: "var(--bg-surface)",
            color: "var(--text-primary)",
            "font-size": "15px",
          }}
        />
        <ul style={{ margin: 0, padding: 0, "list-style": "none" }}>
          <For each={found()}>
            {(song) => (
              <li
                style={{
                  display: "flex",
                  gap: "8px",
                  "align-items": "center",
                  padding: "6px 0",
                  "border-bottom": "1px solid var(--border)",
                }}
              >
                <span style={{ flex: "1 1 auto", "min-width": "0", "overflow-wrap": "anywhere" }}>
                  {songName(song)}
                </span>
                <Button size="sm" variant="secondary" onClick={() => add(song)}>
                  {t("Add")}
                </Button>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </section>
  );
}
