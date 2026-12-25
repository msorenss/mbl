/** One source's rating as the title API returns it. */
export interface SourceRating {
  source: string;
  value: number;
  max: number;
  votes?: number | null;
  url?: string | null;
}

const NAMES: Record<string, string> = {
  imdb: "IMDb",
  rt_critics: "Rotten Tomatoes",
  rt_audience: "RT Audience",
  metacritic: "Metacritic",
  metacritic_user: "Metacritic Users",
  letterboxd: "Letterboxd",
  trakt: "Trakt",
  tmdb: "TMDB",
  rogerebert: "Roger Ebert",
  myanimelist: "MyAnimeList",
  anilist: "AniList",
  tvmaze: "TVmaze",
};

/** The label for a rating source; NFO ratings keep their own name. */
export function ratingName(source: string): string {
  return NAMES[source] ?? source.replace(/^nfo:/, "");
}

/** `8.3`, `87%` or `4.0/5`, depending on the source's scale. */
export function formatRating(r: SourceRating): string {
  if (r.max === 100) return `${Math.round(r.value)}%`;
  if (r.max === 10) return r.value.toFixed(1);
  return `${r.value.toFixed(1)}/${r.max}`;
}

/** Only links to a source's own https page are opened. */
export function safeRatingUrl(url?: string | null): string | undefined {
  if (!url) return undefined;
  try {
    return new URL(url).protocol === "https:" ? url : undefined;
  } catch {
    return undefined;
  }
}

/** Every source the admin can show, in the default order. */
export const RATING_SOURCES = [
  "imdb",
  "rt_critics",
  "rt_audience",
  "metacritic",
  "letterboxd",
  "trakt",
  "tmdb",
  "metacritic_user",
  "rogerebert",
  "myanimelist",
  "anilist",
  "tvmaze",
] as const;
