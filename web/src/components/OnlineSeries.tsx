import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { OnlinePlayer } from "./OnlinePlayer";
import { Badge, Button } from "./ui";

type Hit = components["schemas"]["OnlineSeriesHit"];
type Season = components["schemas"]["OnlineSeason"];
type Episode = components["schemas"]["OnlineSeasonEpisode"];
type Source = components["schemas"]["OnlineEpisodeSource"];

/** The first source of an episode that can play in MBL (not only on its own site). */
export function playableSource(episode: Episode): Source | undefined {
  return episode.sources.find((s) => !s.restriction);
}

/** The next episode after `number` that has a playable source. */
export function nextPlayable(season: Season, number: number): Episode | undefined {
  return season.episodes.find((e) => e.number > number && playableSource(e));
}

/** A show to open at once, e.g. from the "Online series" row on Home. */
export type OpenSeries = { tmdbId: number; title: string; season: number; episode?: number };

/**
 * Series search for WebTV: pick a show on TMDB, then see each episode of a season with the
 * sources web search and installed plugins found. Playing continues with the next episode.
 */
export function OnlineSeries(props: { open?: OpenSeries }) {
  const { t } = useI18n();
  const [lastEpisode, setLastEpisode] = createSignal<number | undefined>(props.open?.episode);
  const [query, setQuery] = createSignal("");
  const [hits, setHits] = createSignal<Hit[]>([]);
  const [season, setSeason] = createSignal<Season | null>(null);
  const [show, setShow] = createSignal<Hit | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [playing, setPlaying] = createSignal<{ episode: Episode; source: Source } | null>(null);
  let request: AbortController | undefined;

  const run = async (work: (signal: AbortSignal) => Promise<void>) => {
    request?.abort();
    const controller = new AbortController();
    request = controller;
    setBusy(true);
    setError("");
    try {
      await work(controller.signal);
    } catch (cause) {
      if (!controller.signal.aborted)
        setError(apiErrorMessage(cause, t("The search did not work.")));
    } finally {
      if (request === controller) {
        request = undefined;
        setBusy(false);
      }
    }
  };

  const search = (event: Event) => {
    event.preventDefault();
    const q = query().trim();
    if (q.length < 2) return;
    setSeason(null);
    setShow(null);
    run(async (signal) => {
      const res = await client.GET("/api/v1/online/series", { params: { query: { q } }, signal });
      if (!res.data) throw new Error(apiErrorMessage(res.error, t("The search did not work.")));
      setHits(res.data);
    });
  };

  const loadSeason = (hit: Hit, number: number, refresh = false) =>
    run(async (signal) => {
      setShow(hit);
      const res = await client.GET("/api/v1/online/series/{tmdbId}/seasons/{season}", {
        params: { path: { tmdbId: hit.tmdbId, season: number }, query: { refresh } },
        signal: AbortSignal.any([signal, AbortSignal.timeout(90_000)]),
      });
      if (!res.data)
        throw new Error(apiErrorMessage(res.error, t("The sources could not be found.")));
      setSeason(res.data);
    });

  onMount(() => {
    const open = props.open;
    if (!open) return;
    loadSeason(
      {
        tmdbId: open.tmdbId,
        title: open.title,
        originalTitle: null,
        year: null,
        overview: null,
        poster: null,
        originCountry: [],
      },
      open.season,
    );
  });

  const play = (episode: Episode) => {
    const source = playableSource(episode);
    if (source) setPlaying({ episode, source });
  };

  const startEpisode =
    (source: Source, episode: Episode) => async (signal: AbortSignal, profile?: string) => {
      const s = season();
      const series = s
        ? {
            tmdbId: s.tmdbId,
            title: s.title,
            poster: s.poster ?? show()?.poster ?? null,
            season: s.season,
            episode: episode.number,
          }
        : null;
      const res = await client.POST("/api/v1/online/series/play", {
        body: {
          provider: source.provider,
          url: source.url,
          streamUrl: source.streamUrl ?? null,
          series,
          profile,
        },
        signal,
      });
      if (series) setLastEpisode(series.episode);
      if (!res.data) throw new Error(apiErrorMessage(res.error, t("onlinePlayerError")));
      return res.data;
    };

  const found = () => season()?.episodes.filter((e) => e.sources.length > 0).length ?? 0;

  return (
    <section aria-label={t("Find a series")} style={{ display: "grid", gap: "16px" }}>
      <form onSubmit={search} style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
        <input
          type="search"
          aria-label={t("Series title")}
          placeholder={t("Series title, for example Singles Inferno")}
          value={query()}
          onInput={(e) => setQuery(e.currentTarget.value)}
          style={{ flex: "1 1 240px", "min-width": "0" }}
        />
        <Button type="submit" disabled={busy() || query().trim().length < 2}>
          {t("Find series")}
        </Button>
      </form>

      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger, #f87171)" }}>
          {error()}
        </p>
      </Show>

      <Show when={!season() && hits().length > 0}>
        <div
          style={{
            display: "grid",
            gap: "12px",
            "grid-template-columns": "repeat(auto-fill, minmax(150px, 1fr))",
          }}
        >
          <For each={hits()}>
            {(hit) => (
              <button
                type="button"
                class="mbl-card"
                disabled={busy()}
                onClick={() => loadSeason(hit, 1)}
                style={{ padding: "8px", "text-align": "left", display: "grid", gap: "6px" }}
              >
                <Show
                  when={hit.poster}
                  fallback={
                    <div
                      style={{
                        "aspect-ratio": "2 / 3",
                        background: "var(--bg-surface)",
                        "border-radius": "8px",
                      }}
                    />
                  }
                >
                  <img
                    src={hit.poster ?? ""}
                    alt=""
                    loading="lazy"
                    style={{
                      width: "100%",
                      "aspect-ratio": "2 / 3",
                      "object-fit": "cover",
                      "border-radius": "8px",
                    }}
                  />
                </Show>
                <strong>{hit.title}</strong>
                <span style={{ color: "var(--text-secondary)", "font-size": "13px" }}>
                  {[
                    hit.year,
                    hit.originCountry.join(", "),
                    hit.originalTitle !== hit.title ? hit.originalTitle : null,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </button>
            )}
          </For>
        </div>
      </Show>

      <Show when={season()}>
        {(s) => (
          <div style={{ display: "grid", gap: "12px" }}>
            <div
              style={{ display: "flex", gap: "8px", "align-items": "center", "flex-wrap": "wrap" }}
            >
              <Button variant="ghost" size="sm" onClick={() => setSeason(null)}>
                {t("Back to results")}
              </Button>
              <h2 style={{ margin: 0, "font-size": "20px" }}>{s().title}</h2>
              <label style={{ display: "flex", gap: "6px", "align-items": "center" }}>
                <span>{t("Season")}</span>
                <select
                  value={String(s().season)}
                  disabled={busy()}
                  onChange={(e) => {
                    const hit = show();
                    if (hit) loadSeason(hit, Number(e.currentTarget.value));
                  }}
                >
                  <For each={s().seasons}>{(n) => <option value={String(n)}>{n}</option>}</For>
                </select>
              </label>
              <Button
                variant="secondary"
                size="sm"
                disabled={busy()}
                onClick={() => {
                  const hit = show();
                  if (hit) loadSeason(hit, s().season, true);
                }}
              >
                {t("Search again")}
              </Button>
            </div>
            <p style={{ margin: 0, color: "var(--text-secondary)" }}>
              {`Sources found for ${found()} of ${s().episodes.length} episodes.`}
            </p>
            <Show when={(s().watchOn ?? []).length > 0}>
              <div
                style={{
                  display: "flex",
                  gap: "8px",
                  "align-items": "center",
                  "flex-wrap": "wrap",
                }}
              >
                <span>{`${t("Available on")} (${s().watchRegion ?? ""}):`}</span>
                <For each={s().watchOn ?? []}>
                  {(p) => (
                    <Badge>
                      <Show when={p.logo}>
                        <img
                          src={p.logo ?? ""}
                          alt=""
                          width="16"
                          height="16"
                          style={{
                            "vertical-align": "middle",
                            "border-radius": "3px",
                            "margin-right": "4px",
                          }}
                        />
                      </Show>
                      {p.kind === "free" || p.kind === "ads" ? `${p.name} (${t("free")})` : p.name}
                    </Badge>
                  )}
                </For>
                <Show when={s().watchLink}>
                  <a href={s().watchLink ?? ""} target="_blank" rel="noopener noreferrer">
                    {t("Where to watch ↗")}
                  </a>
                </Show>
              </div>
            </Show>

            <Show when={playing()}>
              {(p) => (
                <OnlinePlayer
                  source={{
                    id: `${p().source.provider}:${p().source.url}`,
                    url: p().source.url,
                    title: p().episode.title ?? `Episode ${p().episode.number}`,
                    seriesTitle: s().title,
                    seasonNumber: s().season,
                    episodeNumber: p().episode.number,
                    kind: "episode",
                    summary: null,
                    episodes: [],
                    availability: "unchecked",
                    checkedAt: null,
                    mediaUrl: p().source.streamUrl ?? null,
                    hasVideo: null,
                    detail: "",
                  }}
                  start={startEpisode(p().source, p().episode)}
                  onClose={() => setPlaying(null)}
                  onEnded={() => {
                    const next = nextPlayable(s(), p().episode.number);
                    setPlaying(null);
                    if (next) queueMicrotask(() => play(next));
                  }}
                />
              )}
            </Show>

            <ol
              style={{ "list-style": "none", padding: 0, margin: 0, display: "grid", gap: "8px" }}
            >
              <For each={s().episodes}>
                {(episode) => {
                  const playable = () => playableSource(episode);
                  const restricted = () => episode.sources.find((x) => x.restriction);
                  return (
                    <li
                      class="mbl-card"
                      style={{
                        display: "flex",
                        gap: "12px",
                        padding: "10px 12px",
                        "align-items": "center",
                        "flex-wrap": "wrap",
                      }}
                    >
                      <strong style={{ "min-width": "2.5em" }}>{episode.number}</strong>
                      <div style={{ flex: "1 1 200px", "min-width": "0" }}>
                        <div>{episode.title ?? `Episode ${episode.number}`}</div>
                        <div style={{ "font-size": "13px", color: "var(--text-secondary)" }}>
                          {episode.sources.map((x) => x.providerName).join(", ") ||
                            t("No source found")}
                        </div>
                      </div>
                      <Show when={playable()}>
                        <Button size="sm" onClick={() => play(episode)}>
                          {t("Play")}
                        </Button>
                      </Show>
                      <Show when={!playable() && restricted()}>
                        {(r) => (
                          <a
                            href={r().url}
                            target="_blank"
                            rel="noopener noreferrer"
                            title={r().restriction ?? undefined}
                          >
                            {t("Open on the site ↗")}
                          </a>
                        )}
                      </Show>
                      <Show when={episode.sources.length === 0}>
                        <Badge>{t("Missing")}</Badge>
                      </Show>
                      <Show when={lastEpisode() === episode.number}>
                        <Badge>{t("Last played")}</Badge>
                      </Show>
                    </li>
                  );
                }}
              </For>
            </ol>

            <details>
              <summary>{t("Where MBL looked")}</summary>
              <ul>
                <For each={s().providers}>
                  {(p) => (
                    <li>
                      {p.error
                        ? `${p.name}: ${p.error}`
                        : `${p.name}: ${p.pages} pages, ${p.episodes} episodes`}
                    </li>
                  )}
                </For>
              </ul>
            </details>
          </div>
        )}
      </Show>
    </section>
  );
}
