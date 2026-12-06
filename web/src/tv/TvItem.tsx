import { useParams } from "@solidjs/router";
import { createEffect, createSignal, For, on, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { formatClock, formatDuration } from "../utils/time";
import { episodeLabel, progressPercent, TvCard } from "./TvCard";
import { useTv } from "./TvShell";

type ItemDetail = components["schemas"]["ItemDetail"];
type ItemSummary = components["schemas"]["ItemSummary"];
type NextEpisode = components["schemas"]["NextEpisode"];

const PLAYABLE = new Set(["movie", "episode", "track", "extra"]);

/** The picture behind the title: its own backdrop, else the show's, else its still. */
export function heroImage(item: Pick<ItemDetail, "artwork" | "inheritedArtwork">) {
  const art =
    item.artwork.find((a) => a.kind === "backdrop") ??
    item.inheritedArtwork.find((a) => a.kind === "backdrop") ??
    item.artwork.find((a) => a.kind === "thumb");
  return art ? `/api/v1/images/${art.id}?w=1920` : null;
}

export default function TvItem() {
  const { t } = useI18n();
  const params = useParams();
  const { screenReady } = useTv();
  const { playItem, playQueue, playbackRevision } = usePlayer();
  const [item, setItem] = createSignal<ItemDetail | null>(null);
  const [children, setChildren] = createSignal<ItemSummary[]>([]);
  const [next, setNext] = createSignal<NextEpisode | null>(null);
  const [failed, setFailed] = createSignal(false);
  let version = 0;

  const load = async (first: boolean) => {
    const v = ++version;
    const id = Number(params.id);
    if (first) {
      setItem(null);
      setChildren([]);
      setNext(null);
      setFailed(false);
    }
    const [detail, kids] = await Promise.all([
      client.GET("/api/v1/items/{id}", { params: { path: { id } } }).catch(() => undefined),
      client
        .GET("/api/v1/items/{id}/children", { params: { path: { id } } })
        .catch(() => undefined),
    ]);
    if (v !== version) return;
    if (!detail?.data) {
      setFailed(true);
      return;
    }
    setItem(detail.data);
    setChildren(kids?.data ?? []);
    if (detail.data.kind === "show" || detail.data.kind === "season") {
      const n = await client
        .GET("/api/v1/items/{id}/next-episode", { params: { path: { id } } })
        .catch(() => undefined);
      if (v !== version) return;
      setNext(n?.data ?? null);
    }
    if (first) screenReady();
  };
  createEffect(
    on(
      () => params.id,
      () => void load(true),
    ),
  );
  // After playback, positions and the next episode have moved on.
  createEffect(on(playbackRevision, () => void load(false), { defer: true }));

  const play = (
    it: Pick<ItemSummary, "id" | "title" | "kind" | "idx" | "parentIdx">,
    startMs: number,
  ) =>
    playItem({
      itemId: it.id,
      initialStartMs: startMs,
      title: it.title,
      subtitle: episodeLabel(it) ?? undefined,
      autoplayNext: it.kind === "episode",
    });

  const playTracks = (start: number) =>
    playQueue(
      children()
        .filter((c) => c.kind === "track")
        .map((c) => ({ itemId: c.id, title: c.title })),
      start,
    );

  const meta = () => {
    const it = item();
    if (!it) return "";
    return [
      episodeLabel(it),
      it.year,
      it.contentRating,
      it.durationMs ? formatDuration(it.durationMs) : null,
      it.genres.slice(0, 3).join(", ") || null,
    ]
      .filter(Boolean)
      .join("  ·  ");
  };

  const resumeMs = () => item()?.watch.viewOffsetMs ?? 0;
  const episodes = () => children().filter((c) => c.kind === "episode");
  const tracks = () => children().filter((c) => c.kind === "track");
  const containers = () => children().filter((c) => !PLAYABLE.has(c.kind));

  return (
    <>
      <Show when={failed()}>
        <p class="tv-note">{t("Media details could not be loaded.")}</p>
      </Show>
      <Show when={item()}>
        {(it) => (
          <>
            <section
              class="tv-hero"
              style={heroImage(it()) ? { "background-image": `url("${heroImage(it())}")` } : {}}
            >
              <h1>{it().title}</h1>
              <div class="meta">{meta()}</div>
              <Show when={it().summary}>
                <p class="summary">{it().summary}</p>
              </Show>
              <div class="tv-actions">
                <Show when={PLAYABLE.has(it().kind)}>
                  <Show
                    when={resumeMs() > 0}
                    fallback={
                      <button
                        type="button"
                        class="tv-button primary"
                        data-tv-focus
                        data-tv-key="play"
                        onClick={() => play(it(), 0)}
                      >
                        ▶ {t("play")}
                      </button>
                    }
                  >
                    <button
                      type="button"
                      class="tv-button primary"
                      data-tv-focus
                      data-tv-key="resume"
                      onClick={() => play(it(), resumeMs())}
                    >
                      ▶ {t("resume")} ({formatClock(resumeMs())})
                    </button>
                    <button
                      type="button"
                      class="tv-button"
                      data-tv-focus
                      data-tv-key="restart"
                      onClick={() => play(it(), 0)}
                    >
                      {t("Play from start")}
                    </button>
                  </Show>
                </Show>
                <Show when={next()}>
                  {(n) => (
                    <button
                      type="button"
                      class="tv-button primary"
                      data-tv-focus
                      data-tv-key="next"
                      onClick={() => play(n().episode, n().startMs)}
                    >
                      ▶ {n().startMs > 0 ? t("resume") : t("play")}{" "}
                      {episodeLabel(n().episode) ?? n().episode.title}
                    </button>
                  )}
                </Show>
                <Show when={tracks().length > 0}>
                  <button
                    type="button"
                    class="tv-button primary"
                    data-tv-focus
                    data-tv-key="play-all"
                    onClick={() => playTracks(0)}
                  >
                    ▶ {t("Play all")}
                  </button>
                </Show>
              </div>
            </section>

            <Show when={containers().length > 0}>
              <section class="tv-row">
                <div class="tv-strip">
                  <For each={containers()}>{(c) => <TvCard item={c} />}</For>
                </div>
              </section>
            </Show>

            <Show when={episodes().length > 0}>
              <section class="tv-row tv-episodes">
                <For each={episodes()}>
                  {(ep) => (
                    <button
                      type="button"
                      class="tv-episode"
                      data-tv-focus
                      data-tv-key={`ep-${ep.id}`}
                      onClick={() =>
                        play(ep, (progressPercent(ep) ?? 0) < 95 ? (ep.viewOffsetMs ?? 0) : 0)
                      }
                    >
                      <EpisodePicture item={ep} />
                      <span>
                        <span class="title">
                          {ep.idx != null ? `${ep.idx}. ` : ""}
                          {ep.title}
                        </span>
                        <span class="meta tv-note">
                          {" "}
                          {ep.durationMs ? `· ${formatDuration(ep.durationMs)}` : ""}
                          {ep.viewCount ? ` · ✓ ${t("Watched")}` : ""}
                        </span>
                        <Show when={ep.summary}>
                          <span class="summary">{ep.summary}</span>
                        </Show>
                      </span>
                    </button>
                  )}
                </For>
              </section>
            </Show>

            <Show when={tracks().length > 0}>
              <section class="tv-row tv-episodes">
                <For each={tracks()}>
                  {(tr, i) => (
                    <button
                      type="button"
                      class="tv-episode"
                      style={{ "grid-template-columns": "1fr" }}
                      data-tv-focus
                      data-tv-key={`tr-${tr.id}`}
                      onClick={() => playTracks(i())}
                    >
                      <span class="title">
                        {tr.idx != null ? `${tr.idx}. ` : ""}
                        {tr.title}
                      </span>
                    </button>
                  )}
                </For>
              </section>
            </Show>
          </>
        )}
      </Show>
    </>
  );
}

function EpisodePicture(props: { item: ItemSummary }) {
  const src = () => {
    const it = props.item;
    if (it.thumbId) return `/api/v1/images/${it.thumbId}?w=480`;
    if (it.backdropId) return `/api/v1/images/${it.backdropId}?w=480`;
    return null;
  };
  return (
    <span style={{ position: "relative", display: "block" }}>
      <Show when={src()} fallback={<span class="tv-art missing">{props.item.title}</span>}>
        <img src={src() as string} alt="" loading="lazy" />
      </Show>
      <Show when={progressPercent(props.item)}>
        {(pct) => (
          <span class="tv-progress" style={{ bottom: "0" }}>
            <span style={{ width: `${pct()}%` }} />
          </span>
        )}
      </Show>
    </span>
  );
}
