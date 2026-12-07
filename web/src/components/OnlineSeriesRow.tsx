import { A } from "@solidjs/router";
import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { HubRow } from "./ui";

type Recent = components["schemas"]["OnlineRecentSeries"];

/** Where a recent show opens in WebTV: its season, with the last episode marked. */
export function continueHref(show: Recent): string {
  const query = new URLSearchParams({
    tmdb: String(show.tmdbId),
    season: String(show.season),
    episode: String(show.episode),
    title: show.title,
  });
  return `/webtv?${query.toString()}`;
}

/** "Online series" on Home: shows watched in WebTV, the latest first. */
export default function OnlineSeriesRow() {
  const { t } = useI18n();
  const [shows, setShows] = createSignal<Recent[]>([]);
  onMount(async () => {
    const res = await client.GET("/api/v1/online/series/recent").catch(() => undefined);
    setShows((res?.data as Recent[] | undefined) ?? []);
  });
  const forget = async (show: Recent) => {
    const res = await client
      .DELETE("/api/v1/online/series/recent/{tmdbId}", {
        params: { path: { tmdbId: show.tmdbId } },
      })
      .catch(() => undefined);
    if (res && !res.error) setShows((list) => list.filter((s) => s.tmdbId !== show.tmdbId));
  };
  return (
    <Show when={shows().length > 0}>
      <HubRow title={t("Online series")} linkHref="/webtv" linkLabel={t("Open WebTV")}>
        <For each={shows()}>
          {(show) => (
            <div style={{ flex: "0 0 150px", display: "grid", gap: "6px" }}>
              <A
                href={continueHref(show)}
                class="mbl-online-series"
                style={{ color: "var(--text-primary)", "text-decoration": "none" }}
              >
                <Show
                  when={show.poster}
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
                    src={show.poster ?? ""}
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
                <div style={{ "font-weight": "650", "margin-top": "6px" }}>{show.title}</div>
                <div style={{ "font-size": "13px", color: "var(--text-secondary)" }}>
                  {`S${show.season} · E${show.episode}`}
                </div>
              </A>
              <button
                type="button"
                class="mbl-link-button"
                aria-label={`Remove ${show.title} from Online series`}
                onClick={() => void forget(show)}
                style={{
                  background: "none",
                  border: "none",
                  padding: 0,
                  color: "var(--text-muted)",
                  "font-size": "12px",
                  "text-align": "left",
                  cursor: "pointer",
                }}
              >
                {t("Remove")}
              </button>
            </div>
          )}
        </For>
      </HubRow>
    </Show>
  );
}
