import { useNavigate } from "@solidjs/router";
import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { radioQueue } from "../api/music";
import type { components } from "../api/schema";
import { collectTracks, shuffled } from "../api/tracks";
import { useAuth } from "../context/AuthContext";
import { type PlayRequest, usePlayer } from "../context/PlayerContext";
import { useToast } from "../context/ToastContext";
import { useI18n } from "../i18n";
import KaraokeFileUpload from "./KaraokeFileUpload";
import MetadataEditor from "./MetadataEditor";
import { CoverBackdrop } from "./player/NowPlaying";
import UsdbKaraoke from "./UsdbKaraoke";
import { Button, Chip } from "./ui";

type ItemDetailDto = components["schemas"]["ItemDetail"];
type ItemSummary = components["schemas"]["ItemSummary"];

/** Total length as "42 min" or "1 h 5 min". */
export function totalLength(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

type MusicInfo = components["schemas"]["MusicInfo"];

/** "Album", or MusicBrainz's type ("EP · Live", "Group"). */
export function eyebrow(kind: string, music?: MusicInfo | null): string {
  const base = kind === "artist" ? "Artist" : kind === "album" ? "Album" : "Track";
  if (kind === "track" || !music?.kind) return base;
  if (kind === "artist") return music.kind === "Person" ? base : music.kind;
  return [music.kind, music.secondaryTypes].filter(Boolean).join(" · ");
}

/** Country and years of an artist: "Sweden", "1972–1982", "b. 1981". */
export function artistFacts(music: MusicInfo | null | undefined, locale: string): string[] {
  if (!music) return [];
  const out: string[] = [];
  if (music.country) {
    try {
      out.push(
        new Intl.DisplayNames([locale, "en"], { type: "region" }).of(music.country) ??
          music.country,
      );
    } catch {
      out.push(music.country);
    }
  }
  const year = (d?: string | null) => d?.slice(0, 4);
  const begin = year(music.beginDate);
  const end = year(music.endDate);
  if (begin && end) out.push(`${begin}–${end}`);
  else if (begin) out.push(music.kind === "Person" ? `b. ${begin}` : `${begin}–`);
  return out;
}

/** Tracks in album order: disc, then number, then title. */
export function albumOrder(tracks: ItemSummary[]): ItemSummary[] {
  return [...tracks].sort(
    (a, b) =>
      (a.parentIdx ?? 0) - (b.parentIdx ?? 0) ||
      (a.idx ?? 0) - (b.idx ?? 0) ||
      a.title.localeCompare(b.title),
  );
}

/** Queue entries for an album's tracks. */
export function albumQueue(tracks: ItemSummary[], album: ItemDetailDto): PlayRequest[] {
  return tracks.map((t) => ({
    itemId: t.id,
    initialStartMs: 0,
    title: t.title,
    subtitle: album.title,
    albumId: album.id,
  }));
}

const coverStyle = (round: boolean) => ({
  width: "min(240px, 60vw)",
  "aspect-ratio": "1 / 1",
  "border-radius": round ? "50%" : "var(--radius-lg)",
  "object-fit": "cover" as const,
  background: "var(--bg-elevated, var(--bg-surface))",
  "box-shadow": "0 12px 40px rgba(0, 0, 0, 0.35)",
  "flex-shrink": "0",
});

/** A square (or, for artists, round) picture, or the title's first letter. */
function Cover(props: { src: string | null; title: string; round?: boolean }) {
  const [failed, setFailed] = createSignal(false);
  return (
    <Show
      when={props.src && !failed()}
      fallback={
        <div
          aria-hidden="true"
          style={{
            ...coverStyle(props.round ?? false),
            display: "flex",
            "align-items": "center",
            "justify-content": "center",
            "font-size": "72px",
            "font-weight": "700",
            color: "var(--text-muted)",
          }}
        >
          {props.title.trim().charAt(0).toUpperCase() || "♫"}
        </div>
      }
    >
      <img
        src={props.src as string}
        alt=""
        style={coverStyle(props.round ?? false)}
        onError={() => setFailed(true)}
      />
    </Show>
  );
}

/** "3:07" from milliseconds. */
export function trackTime(ms: number | null | undefined): string {
  if (!ms || ms <= 0) return "";
  const seconds = Math.round(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** A square album card (round for artists) that opens its page, with a play button. */
export function MusicCard(props: { item: ItemSummary; busy?: boolean; onPlay: () => void }) {
  const round = () => props.item.kind === "artist";
  const letter = () => props.item.title.trim().charAt(0).toUpperCase() || "♫";
  return (
    <div class="mbl-album-card">
      <a href={`/item/${props.item.id}`} class="mbl-album-link">
        <Show
          when={props.item.posterId}
          fallback={
            <div
              class="mbl-album-cover mbl-album-cover-empty"
              classList={{ "mbl-album-round": round() }}
              aria-hidden="true"
            >
              {letter()}
            </div>
          }
        >
          <img
            class="mbl-album-cover"
            classList={{ "mbl-album-round": round() }}
            src={`/api/v1/images/${props.item.posterId}?w=320`}
            alt=""
            loading="lazy"
          />
        </Show>
        <span class="mbl-album-title">{props.item.title}</span>
        <Show when={!round() && props.item.year}>
          <span class="mbl-album-year">{props.item.year}</span>
        </Show>
      </a>
      <div class="mbl-album-play-spot">
        <button
          type="button"
          class="mbl-album-play"
          aria-label={`Play ${props.item.title}`}
          title="Play"
          disabled={props.busy}
          onClick={() => props.onPlay()}
        >
          ▶
        </button>
      </div>
    </div>
  );
}

/** The page of an artist, an album or a track. */
export default function MusicDetail(props: {
  item: ItemDetailDto;
  children: ItemSummary[];
  onChanged: () => void;
}) {
  const navigate = useNavigate();
  const { user } = useAuth();
  const { playQueue, addToQueue } = usePlayer();
  const { showToast } = useToast();
  const { locale } = useI18n();
  const [busy, setBusy] = createSignal(false);

  const kind = () => props.item.kind;
  const picture = () => {
    const own = props.item.artwork.find((a) => a.kind === "poster");
    const inherited = props.item.inheritedArtwork?.find((a) => a.kind === "poster");
    const art = own ?? inherited;
    return art ? `/api/v1/images/${art.id}?w=480` : null;
  };
  // The album's artist, or the track's album (and its artist).
  const [parent] = createResource(
    () => props.item.parentId ?? null,
    async (id) => (await client.GET("/api/v1/items/{id}", { params: { path: { id } } })).data,
  );
  const [grandparent] = createResource(
    () => (kind() === "track" ? (parent()?.parentId ?? null) : null),
    async (id) => (await client.GET("/api/v1/items/{id}", { params: { path: { id } } })).data,
  );
  // Admins with a USDB account may fetch a karaoke file for a track.
  const [usdbReady] = createResource(
    () => (kind() === "track" && user()?.isAdmin ? props.item.id : null),
    async () => (await client.GET("/api/v1/system/usdb")).data?.configured ?? false,
  );
  const tracks = () => albumOrder(props.children.filter((c) => c.kind === "track"));
  const albums = () =>
    props.children
      .filter((c) => c.kind === "album")
      .sort((a, b) => (b.year ?? 0) - (a.year ?? 0) || a.title.localeCompare(b.title));
  const lengthMs = () => tracks().reduce((sum, t) => sum + (t.durationMs ?? 0), 0);

  const run = async (work: () => Promise<void>, failure: string) => {
    setBusy(true);
    try {
      await work();
    } catch {
      showToast({ title: "Error", message: failure, type: "danger" });
    } finally {
      setBusy(false);
    }
  };
  const playAll = (shuffle: boolean) =>
    run(async () => {
      if (kind() === "track") {
        playQueue([
          {
            itemId: props.item.id,
            initialStartMs: 0,
            title: props.item.title,
            subtitle: parent()?.title,
            albumId: props.item.parentId ?? undefined,
          },
        ]);
        return;
      }
      const queue =
        kind() === "album"
          ? albumQueue(tracks(), props.item)
          : await collectTracks(props.item.id, props.item.kind);
      if (queue.length === 0) {
        showToast({ title: "Nothing to play", message: "No tracks were found.", type: "info" });
        return;
      }
      playQueue(shuffle ? shuffled(queue) : queue);
    }, "Could not load the tracks.");
  const startRadio = () =>
    run(async () => {
      const { queue, sonic } = await radioQueue(props.item.id);
      if (queue.length === 0) {
        showToast({ title: "Nothing to play", message: "No tracks were found.", type: "info" });
        return;
      }
      if (!sonic)
        showToast({
          title: "Radio",
          message: "The music is not analysed yet, so the radio plays this artist for now.",
          type: "info",
        });
      playQueue(queue);
    }, "Could not start the radio.");
  const playAlbum = (album: ItemSummary) =>
    run(async () => {
      const queue = await collectTracks(album.id, "album");
      playQueue(queue.map((entry) => ({ ...entry, subtitle: album.title })));
    }, "Could not load the tracks.");

  const facts = () => {
    const out: string[] = [];
    if (props.item.year) out.push(String(props.item.year));
    if (kind() === "album" && tracks().length > 0) {
      out.push(tracks().length === 1 ? "1 track" : `${tracks().length} tracks`);
      out.push(totalLength(lengthMs()));
    }
    if (kind() === "artist" && albums().length > 0)
      out.push(albums().length === 1 ? "1 album" : `${albums().length} albums`);
    if (kind() === "track" && props.item.durationMs) out.push(trackTime(props.item.durationMs));
    if (props.item.studio) out.push(props.item.studio);
    if (kind() === "artist") out.push(...artistFacts(props.item.music, locale()));
    return out;
  };

  return (
    <div class="mbl-music-page" style={{ position: "relative" }}>
      <CoverBackdrop src={picture()} />
      <div
        style={{
          position: "relative",
          "z-index": 1,
          "max-width": "1100px",
          margin: "0 auto",
          padding: "var(--space-6) 0",
        }}
      >
        <button
          type="button"
          class="mbl-link-button"
          onClick={() =>
            navigate(
              props.item.parentId
                ? `/item/${props.item.parentId}`
                : `/library/${props.item.libraryId}`,
            )
          }
          style={{ "margin-bottom": "var(--space-4)" }}
        >
          ← {props.item.parentId ? (parent()?.title ?? "Back") : "Back to library"}
        </button>

        <section
          style={{
            display: "flex",
            "flex-wrap": "wrap",
            gap: "var(--space-6)",
            "align-items": "flex-end",
          }}
        >
          <Cover src={picture()} title={props.item.title} round={kind() === "artist"} />
          <div style={{ flex: "1 1 280px", "min-width": "0", display: "grid", gap: "10px" }}>
            <small
              style={{
                "text-transform": "uppercase",
                "letter-spacing": "0.08em",
                color: "var(--text-muted)",
                "font-weight": "600",
              }}
            >
              {eyebrow(kind(), props.item.music)}
            </small>
            <h1 style={{ margin: 0, "line-height": 1.1 }}>{props.item.title}</h1>
            <Show when={kind() !== "artist" && parent()}>
              {(p) => (
                <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
                  <Show when={kind() === "track" && grandparent()}>
                    {(a) => (
                      <>
                        <a href={`/item/${a().id}`} style={{ "font-weight": "600" }}>
                          {a().title}
                        </a>
                        <span aria-hidden="true">·</span>
                      </>
                    )}
                  </Show>
                  <a href={`/item/${p().id}`} style={{ "font-weight": "600" }}>
                    {p().title}
                  </a>
                </div>
              )}
            </Show>
            <Show when={facts().length > 0}>
              <div style={{ color: "var(--text-secondary)", "font-size": "14px" }}>
                {facts().join(" · ")}
              </div>
            </Show>
            <Show when={props.item.genres.length > 0}>
              <div style={{ display: "flex", gap: "6px", "flex-wrap": "wrap" }}>
                <For each={props.item.genres}>{(g) => <Chip label={g} />}</For>
              </div>
            </Show>
            <div style={{ display: "flex", gap: "var(--space-3)", "flex-wrap": "wrap" }}>
              <Button onClick={() => void playAll(false)} disabled={busy()}>
                ▶ Play
              </Button>
              <Show when={kind() !== "track"}>
                <Button variant="secondary" onClick={() => void playAll(true)} disabled={busy()}>
                  Shuffle
                </Button>
              </Show>
              <Button
                variant="secondary"
                onClick={() => void startRadio()}
                disabled={busy()}
                title="Tracks that sound like this"
              >
                Radio
              </Button>
              <Show when={usdbReady()}>
                <UsdbKaraoke
                  itemId={props.item.id}
                  artist={grandparent()?.title}
                  title={props.item.title}
                />
              </Show>
              <Show when={kind() === "track" && user()?.isAdmin}>
                <KaraokeFileUpload itemId={props.item.id} />
              </Show>
            </div>
          </div>
        </section>

        <Show when={props.item.summary}>
          <p
            style={{
              "margin-top": "var(--space-6)",
              "max-width": "70ch",
              "line-height": 1.6,
              color: "var(--text-secondary)",
              "white-space": "pre-line",
            }}
          >
            {props.item.summary}
          </p>
          <Show when={props.item.music?.bioUrl}>
            {(url) => (
              <small style={{ color: "var(--text-muted)" }}>
                <a href={url()} target="_blank" rel="noopener noreferrer">
                  Wikipedia
                </a>{" "}
                · CC BY-SA 4.0
              </small>
            )}
          </Show>
        </Show>

        <Show when={kind() === "album" && tracks().length > 0}>
          <ol class="mbl-tracklist" aria-label="Tracks">
            <For each={tracks()}>
              {(track, index) => (
                <li class="mbl-track">
                  <button
                    type="button"
                    class="mbl-track-play"
                    onClick={() => playQueue(albumQueue(tracks(), props.item), index())}
                    aria-label={`Play ${track.title}`}
                  >
                    <span class="mbl-track-no">{track.idx ?? index() + 1}</span>
                    <span class="mbl-track-title">{track.title}</span>
                    <span class="mbl-track-time">{trackTime(track.durationMs)}</span>
                  </button>
                  <button
                    type="button"
                    class="mbl-track-more"
                    title="Add to queue"
                    aria-label={`Add to queue: ${track.title}`}
                    onClick={() => {
                      addToQueue(albumQueue([track], props.item)[0]);
                      showToast({ title: "Added to queue", message: track.title, type: "info" });
                    }}
                  >
                    +
                  </button>
                </li>
              )}
            </For>
          </ol>
        </Show>

        <Show when={kind() === "artist" && albums().length > 0}>
          <h2 style={{ "margin-top": "var(--space-8)" }}>Albums</h2>
          <div class="mbl-album-grid">
            <For each={albums()}>
              {(album) => (
                <MusicCard item={album} busy={busy()} onPlay={() => void playAlbum(album)} />
              )}
            </For>
          </div>
        </Show>

        <Show when={user()?.isAdmin}>
          <div style={{ "margin-top": "var(--space-8)" }}>
            <MetadataEditor itemId={props.item.id} onSaved={props.onChanged} />
          </div>
        </Show>
      </div>
    </div>
  );
}
