import { createSignal, Show } from "solid-js";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { frameUrl } from "../utils/frameUrl";
import { Button } from "./ui/Button";

type ItemSummary = components["schemas"]["ItemSummary"];
type MissingEpisode = components["schemas"]["MissingEpisode"];
type MissingSeason = components["schemas"]["MissingSeason"];

/** A row in a season's list: an episode the library has, or one TMDB says has aired. */
export type SeasonEntry =
  | { kind: "have"; item: ItemSummary }
  | { kind: "missing"; episode: MissingEpisode };

/**
 * The library's episodes with the missing ones put in by number. Episodes without a number keep
 * their place; if any are unnumbered, the missing ones go last.
 */
export function withMissing(items: ItemSummary[], missing: MissingEpisode[]): SeasonEntry[] {
  const have: SeasonEntry[] = items.map((item) => ({ kind: "have", item }));
  if (missing.length === 0) return have;
  const gaps: SeasonEntry[] = [...missing]
    .sort((a, b) => a.episode - b.episode)
    .map((episode) => ({ kind: "missing", episode }));
  if (items.some((i) => i.kind === "episode" && i.idx == null)) return [...have, ...gaps];
  const number = (e: SeasonEntry) => (e.kind === "have" ? (e.item.idx ?? 0) : e.episode.episode);
  return [...have, ...gaps].sort((a, b) => number(a) - number(b));
}

export interface EpisodeRowProps {
  episode: ItemSummary;
  onPlay: () => void;
}

/** "45 min" or "1 h 5 min". */
function runtime(ms?: number | null): string | null {
  if (!ms || ms <= 0) return null;
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return `${minutes} min`;
  const rest = minutes % 60;
  return rest ? `${Math.floor(minutes / 60)} h ${rest} min` : `${Math.floor(minutes / 60)} h`;
}

/** An air date (`YYYY-MM-DD`) in the viewer's language; the raw text if it does not parse. */
export function airDate(value: string, locale?: string): string {
  const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(value);
  if (!match) return value;
  const date = new Date(Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3])));
  return date.toLocaleDateString(locale, {
    year: "numeric",
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  });
}

/** A show's seasons with the wholly missing ones put in by number (last if any is unnumbered). */
export function withMissingSeasons(
  items: ItemSummary[],
  seasons: MissingSeason[],
): (SeasonEntry | { kind: "missingSeason"; season: MissingSeason })[] {
  type Entry = SeasonEntry | { kind: "missingSeason"; season: MissingSeason };
  const all: Entry[] = [
    ...withMissing(items, []),
    ...seasons.map((season) => ({ kind: "missingSeason" as const, season })),
  ];
  if (items.some((i) => i.idx == null)) return all;
  const number = (e: Entry) =>
    e.kind === "have" ? (e.item.idx ?? 0) : e.kind === "missingSeason" ? e.season.season : 0;
  return all.sort((a, b) => number(a) - number(b));
}

/**
 * One episode in a season's list: its own still (else a picture from the video, else the
 * show's backdrop), number and title, air date, runtime, ratings, progress and overview.
 */
export default function EpisodeRow(props: EpisodeRowProps) {
  const { t, locale } = useI18n();
  const ep = () => props.episode;
  // 0 = the still, 1 = a frame from the video, 2 = the show's backdrop, 3 = nothing.
  const [step, setStep] = createSignal(0);
  const sources = () => [
    ep().thumbId ? `/api/v1/images/${ep().thumbId}?w=480` : null,
    frameUrl(ep(), false),
    ep().backdropId ? `/api/v1/images/${ep().backdropId}?w=480` : null,
  ];
  const image = () => {
    const list = sources();
    for (let i = step(); i < list.length; i++) {
      if (list[i]) return list[i];
    }
    return null;
  };
  const failed = () => {
    const list = sources();
    const current = list.indexOf(image());
    setStep(current < 0 ? list.length : current + 1);
  };
  const progress = () => {
    const dur = ep().durationMs ?? 0;
    if (dur <= 0 || ep().viewOffsetMs <= 0) return 0;
    return Math.min(100, Math.round((ep().viewOffsetMs / dur) * 100));
  };
  const watched = () => ep().viewCount > 0 && ep().viewOffsetMs <= 0;
  const facts = () =>
    [
      ep().airDate ? airDate(ep().airDate as string, locale()) : null,
      runtime(ep().durationMs),
    ].filter(Boolean) as string[];

  return (
    <div class="mbl-episode-row" data-testid="episode-row">
      <a
        class="mbl-episode-row-still"
        href={`/item/${ep().id}`}
        aria-label={ep().title}
        tabIndex={-1}
      >
        <Show when={image()} fallback={<span class="mbl-episode-row-placeholder">🎬</span>}>
          <img src={image() || ""} alt="" loading="lazy" onError={failed} />
        </Show>
        <Show when={watched()}>
          <span class="mbl-episode-row-watched" title={t("Watched")}>
            ✓
          </span>
        </Show>
        <Show when={progress() > 0}>
          <span class="mbl-episode-row-progress">
            <span style={{ width: `${progress()}%` }} />
          </span>
        </Show>
      </a>
      <div class="mbl-episode-row-body">
        <div class="mbl-episode-row-title">
          <a href={`/item/${ep().id}`}>
            <Show when={ep().idx != null}>
              <span class="mbl-episode-row-number">{ep().idx}.</span>{" "}
            </Show>
            {ep().title}
          </a>
        </div>
        <div class="mbl-episode-row-facts">
          {facts().join(" · ")}
          <Show when={ep().rating}>
            {(rating) => (
              <span class="mbl-episode-row-rating" title="TMDB">
                ★ {rating().toFixed(1)}
              </span>
            )}
          </Show>
          <Show when={ep().imdbRating}>
            {(rating) => (
              <span class="mbl-episode-row-rating" title="IMDb">
                IMDb {rating().toFixed(1)}
              </span>
            )}
          </Show>
          <Show when={ep().myRating}>
            {(mine) => (
              <span class="mbl-episode-row-mine" title={t("My rating")}>
                ♥ {(mine() / 2).toFixed(mine() % 2 ? 1 : 0)}/5
              </span>
            )}
          </Show>
        </div>
        <Show when={ep().summary}>
          <p class="mbl-episode-row-summary">{ep().summary}</p>
        </Show>
      </div>
      <Button size="sm" variant="primary" onClick={() => props.onPlay()}>
        ▶ Play
      </Button>
    </div>
  );
}

/** An aired episode the library does not have, greyed out. */
export function MissingEpisodeRow(props: { episode: MissingEpisode }) {
  const { t, locale } = useI18n();
  const ep = () => props.episode;
  return (
    <div class="mbl-episode-row mbl-episode-row-missing" data-testid="missing-episode-row">
      <div class="mbl-episode-row-still" aria-hidden="true">
        <span class="mbl-episode-row-placeholder">🎬</span>
      </div>
      <div class="mbl-episode-row-body">
        <div class="mbl-episode-row-title">
          <span class="mbl-episode-row-number">{ep().episode}.</span>{" "}
          {ep().title ?? `Episode ${ep().episode}`}
        </div>
        <div class="mbl-episode-row-facts">
          <span class="mbl-episode-row-badge">{t("Missing")}</span>
          <Show when={ep().airDate}>{(date) => <span>{airDate(date(), locale())}</span>}</Show>
        </div>
        <Show when={ep().summary}>
          <p class="mbl-episode-row-summary">{ep().summary}</p>
        </Show>
      </div>
    </div>
  );
}
