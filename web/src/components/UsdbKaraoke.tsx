import { createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { Button, Dialog } from "./ui";

type UsdbSong = components["schemas"]["UsdbSong"];

const fieldStyle = {
  width: "100%",
  padding: "8px 10px",
  "border-radius": "var(--radius-md)",
  border: "1px solid var(--border)",
  background: "var(--bg-base)",
  color: "var(--text-primary)",
  "font-size": "14px",
};

/** One line of facts for a USDB search result. */
export function usdbFacts(song: UsdbSong): string {
  const out: string[] = [];
  if (song.language) out.push(song.language);
  if (song.year) out.push(song.year);
  if (song.edition) out.push(song.edition);
  if (song.golden) out.push("Golden notes");
  out.push(song.views === 1 ? "1 view" : `${song.views} views`);
  return out.join(" · ");
}

/**
 * A track page's "Karaoke file from USDB" (admins): search USDB by artist and title and save
 * the chosen UltraStar file next to the track's audio.
 */
export default function UsdbKaraoke(props: { itemId: number; artist?: string; title: string }) {
  const [open, setOpen] = createSignal(false);
  const [artist, setArtist] = createSignal("");
  const [title, setTitle] = createSignal("");
  const [songs, setSongs] = createSignal<UsdbSong[] | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  // A song whose file would replace the one already next to the track.
  const [replacing, setReplacing] = createSignal<number | null>(null);

  const start = () => {
    setArtist(props.artist ?? "");
    setTitle(props.title);
    setSongs(null);
    setError("");
    setNotice("");
    setReplacing(null);
    setOpen(true);
    void search();
  };

  const search = async (e?: Event) => {
    e?.preventDefault();
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.GET("/api/v1/karaoke/usdb/search", {
      params: { query: { artist: artist(), title: title() } },
    });
    setBusy(false);
    if (!result.data) {
      setSongs(null);
      setError(apiErrorMessage(result.error, "Could not search USDB."));
      return;
    }
    setSongs(result.data);
  };

  const use = async (songId: number, replace: boolean) => {
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.POST("/api/v1/items/{id}/karaoke/usdb", {
      params: { path: { id: props.itemId } },
      body: { songId, replace },
    });
    setBusy(false);
    if (result.response.status === 409 && !replace) {
      setReplacing(songId);
      return;
    }
    setReplacing(null);
    if (!result.data) {
      setError(apiErrorMessage(result.error, "Could not save the karaoke file."));
      return;
    }
    setNotice(`Saved ${result.data.file} next to the track.`);
  };

  return (
    <>
      <Button variant="secondary" onClick={start}>
        Karaoke file from USDB
      </Button>
      <Dialog open={open()} onOpenChange={setOpen} title="Karaoke file from USDB">
        <div style={{ display: "grid", gap: "12px", "min-width": "0" }}>
          <form onSubmit={search} style={{ display: "grid", gap: "8px" }}>
            <label style={{ display: "grid", gap: "4px", "font-size": "13px" }}>
              <span>Artist</span>
              <input
                value={artist()}
                onInput={(e) => setArtist(e.currentTarget.value)}
                style={fieldStyle}
              />
            </label>
            <label style={{ display: "grid", gap: "4px", "font-size": "13px" }}>
              <span>Title</span>
              <input
                value={title()}
                onInput={(e) => setTitle(e.currentTarget.value)}
                style={fieldStyle}
              />
            </label>
            <div>
              <Button type="submit" size="md" disabled={busy()}>
                {busy() ? "Searching…" : "Search"}
              </Button>
            </div>
          </form>
          <Show when={error()}>
            <p role="alert" style={{ color: "var(--danger)", margin: 0 }}>
              {error()}
            </p>
          </Show>
          <Show when={notice()}>
            <p role="status" style={{ margin: 0 }}>
              {notice()}
            </p>
          </Show>
          <Show when={replacing() !== null}>
            <div role="alert" style={{ display: "grid", gap: "8px" }}>
              <span>A karaoke file is already next to this track.</span>
              <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
                <Button
                  size="md"
                  disabled={busy()}
                  onClick={() => void use(replacing() ?? 0, true)}
                >
                  Replace it
                </Button>
                <Button variant="secondary" size="md" onClick={() => setReplacing(null)}>
                  Keep it
                </Button>
              </div>
            </div>
          </Show>
          <Show when={songs()}>
            {(list) => (
              <Show
                when={list().length > 0}
                fallback={<p style={{ margin: 0 }}>No songs found on USDB.</p>}
              >
                <ul
                  style={{
                    "list-style": "none",
                    margin: 0,
                    padding: 0,
                    display: "grid",
                    gap: "8px",
                    "max-height": "50vh",
                    overflow: "auto",
                  }}
                >
                  <For each={list()}>
                    {(song) => (
                      <li
                        style={{
                          display: "flex",
                          gap: "12px",
                          "align-items": "center",
                          "justify-content": "space-between",
                          padding: "8px 10px",
                          border: "1px solid var(--border)",
                          "border-radius": "var(--radius-md)",
                        }}
                      >
                        <span style={{ "min-width": 0 }}>
                          <strong>{`${song.artist} – ${song.title}`}</strong>
                          <br />
                          <small style={{ color: "var(--text-secondary)" }}>
                            {usdbFacts(song)}
                          </small>
                        </span>
                        <Button
                          size="md"
                          variant="secondary"
                          disabled={busy()}
                          onClick={() => void use(song.id, false)}
                        >
                          Use this file
                        </Button>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            )}
          </Show>
          <small style={{ color: "var(--text-muted)" }}>
            Only the text file is fetched (notes and lyrics). The music must be your own.
          </small>
        </div>
      </Dialog>
    </>
  );
}
