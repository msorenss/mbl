import { createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { Button, Dialog } from "./ui";

type UsdbSong = components["schemas"]["UsdbSong"];
/** A search result, with the YouTube videos its USDB page links to once they are known. */
type Found = { song: UsdbSong; videos?: string[]; sameVideo?: boolean };

/** The Karaoke page playing a YouTube video, with the song's name as the title. */
export function webTvLink(videoId: string, title: string): string {
  const play = `https://www.youtube.com/watch?v=${videoId}`;
  return `/karaoke?${new URLSearchParams({ play, title }).toString()}`;
}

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
 * the chosen UltraStar file next to the track's audio. Each result can show the YouTube videos
 * its USDB page links to, to play in WebTV. For a video playing in WebTV (`songKey`), the
 * files whose page links to that very video come first: their timing fits it.
 */
export default function UsdbKaraoke(props: {
  itemId: number;
  artist?: string;
  title: string;
  songKey?: string;
  onSaved?: () => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [artist, setArtist] = createSignal("");
  const [title, setTitle] = createSignal("");
  const [songs, setSongs] = createSignal<Found[] | null>(null);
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
    void (props.songKey ? findForVideo(props.songKey) : search());
  };

  /** USDB files for the playing video, those made for it first. */
  const findForVideo = async (key: string) => {
    setBusy(true);
    const result = await client.GET("/api/v1/online/songs/{key}/karaoke/usdb", {
      params: { path: { key } },
    });
    setBusy(false);
    if (!result.data) {
      setSongs(null);
      setError(apiErrorMessage(result.error, "Could not search USDB."));
      return;
    }
    setSongs(result.data);
  };

  /** The videos a result's USDB page links to. */
  const findVideos = async (songId: number) => {
    const result = await client.GET("/api/v1/karaoke/usdb/{id}/videos", {
      params: { path: { id: songId } },
    });
    if (!result.data) {
      setError(apiErrorMessage(result.error, "Could not search USDB."));
      return;
    }
    const videos = result.data;
    setSongs((list) => list?.map((f) => (f.song.id === songId ? { ...f, videos } : f)) ?? null);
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
    setSongs(result.data.map((song) => ({ song })));
  };

  const use = async (songId: number, replace: boolean) => {
    setBusy(true);
    setError("");
    setNotice("");
    const result = props.songKey
      ? await client.POST("/api/v1/online/songs/{key}/karaoke/usdb", {
          params: { path: { key: props.songKey } },
          body: { songId, replace },
        })
      : await client.POST("/api/v1/items/{id}/karaoke/usdb", {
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
    setNotice(
      props.songKey
        ? "Saved the karaoke file for this video."
        : `Saved ${result.data.file} next to the track.`,
    );
    props.onSaved?.();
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
            <p role="alert" style={{ color: "var(--danger-text)", margin: 0 }}>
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
              <span>
                {props.songKey
                  ? "This video already has a karaoke file."
                  : "A karaoke file is already next to this track."}
              </span>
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
                    {(found) => (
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
                          <strong>{`${found.song.artist} – ${found.song.title}`}</strong>
                          <br />
                          <small style={{ color: "var(--text-secondary)" }}>
                            {usdbFacts(found.song)}
                          </small>
                          <Show when={found.sameVideo}>
                            <br />
                            <small style={{ color: "var(--accent-text)" }}>
                              Made for this video
                            </small>
                          </Show>
                          <Show when={!props.songKey && found.videos}>
                            {(videos) => (
                              <>
                                <br />
                                <Show
                                  when={videos().length > 0}
                                  fallback={<small>No video on its USDB page.</small>}
                                >
                                  <small>
                                    <For each={videos()}>
                                      {(id, index) => (
                                        <>
                                          {index() > 0 ? " · " : ""}
                                          <a
                                            href={webTvLink(
                                              id,
                                              `${found.song.artist} – ${found.song.title}`,
                                            )}
                                          >
                                            {videos().length > 1
                                              ? `Play video ${index() + 1} in WebTV`
                                              : "Play the video in WebTV"}
                                          </a>
                                        </>
                                      )}
                                    </For>
                                  </small>
                                </Show>
                              </>
                            )}
                          </Show>
                        </span>
                        <span style={{ display: "grid", gap: "6px" }}>
                          <Button
                            size="md"
                            variant="secondary"
                            disabled={busy()}
                            onClick={() => void use(found.song.id, false)}
                          >
                            Use this file
                          </Button>
                          <Show when={!props.songKey && !found.videos}>
                            <Button
                              size="sm"
                              variant="ghost"
                              onClick={() => void findVideos(found.song.id)}
                            >
                              Find its video
                            </Button>
                          </Show>
                        </span>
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
