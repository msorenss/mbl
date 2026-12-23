import { Navigate, useSearchParams } from "@solidjs/router";
import { createEffect, createSignal, Match, on, Show, Switch } from "solid-js";
import { OnlineSearch } from "../components/OnlineSearch";
import { OnlineSeries, type OpenSeries } from "../components/OnlineSeries";
import { Row, SegmentedControl } from "../components/ui";
import { useAuth } from "../context/AuthContext";
import { useI18n } from "../i18n";

/** Karaoke was a tab here until 2.13.1: old links open its own page, with the same list or video. */
function karaokeLink(params: Record<string, unknown>): string {
  const query = new URLSearchParams();
  for (const key of ["list", "play", "title"]) {
    const value = params[key];
    if (typeof value === "string") query.set(key, value);
  }
  return query.size > 0 ? `/karaoke?${query.toString()}` : "/karaoke";
}

export function WebTv() {
  const [params] = useSearchParams();
  return (
    <Show when={params.tab === "karaoke"} fallback={<WebTvPage />}>
      <Navigate href={karaokeLink(params)} />
    </Show>
  );
}

function WebTvPage() {
  const { user } = useAuth();
  const { t } = useI18n();
  // `?tmdb=<id>&season=<n>&episode=<n>&title=<name>` opens a show, e.g. from Home;
  // `?play=<address>&title=<name>` plays a page; `?tab=web` opens the web search.
  const [params, setParams] = useSearchParams();
  const play = () => (typeof params.play === "string" ? params.play : undefined);
  type Mode = "series" | "web";
  const initial = (): Mode => (play() || params.tab === "web" ? "web" : "series");
  const [mode, setMode] = createSignal<Mode>(initial());
  // A page to play, asked for while WebTV is open.
  createEffect(
    on(
      play,
      (address) => {
        if (address) setMode("web");
      },
      { defer: true },
    ),
  );
  const chooseMode = (next: Mode) => {
    setMode(next);
    setParams({
      tab: next === "series" ? undefined : next,
      play: undefined,
      title: undefined,
    });
  };
  const open = (): OpenSeries | undefined => {
    const tmdbId = Number(params.tmdb);
    const season = Number(params.season);
    if (!Number.isInteger(tmdbId) || tmdbId <= 0 || !Number.isInteger(season) || season < 0)
      return undefined;
    const episode = Number(params.episode);
    const title = typeof params.title === "string" ? params.title : "";
    return { tmdbId, season, title, episode: Number.isInteger(episode) ? episode : undefined };
  };

  return (
    <div style={{ "max-width": "1100px", margin: "0 auto", padding: "16px 20px 48px" }}>
      {/* Page Header */}
      <div
        style={{
          display: "flex",
          "align-items": "center",
          "justify-content": "space-between",
          "margin-bottom": "24px",
          "border-bottom": "1px solid var(--border)",
          "padding-bottom": "16px",
        }}
      >
        <div>
          <Row gap={3} align="center">
            <h1
              style={{
                margin: 0,
                "font-size": "26px",
                "font-weight": "800",
                "letter-spacing": "-0.5px",
              }}
            >
              WebTV
            </h1>
          </Row>
          <p style={{ margin: "6px 0 0", color: "var(--text-secondary)", "font-size": "14px" }}>
            {t("onlineDescription")}
          </p>
        </div>
      </div>

      <div style={{ "margin-bottom": "16px" }}>
        <SegmentedControl
          ariaLabel={t("How to search")}
          value={mode()}
          onChange={chooseMode}
          options={[
            { value: "series", label: t("By series") },
            { value: "web", label: t("Web search") },
          ]}
        />
      </div>

      <Switch>
        <Match when={mode() === "series"}>
          <OnlineSeries open={open()} />
        </Match>
        <Match when={mode() === "web"}>
          <OnlineSearch
            admin={user()?.isAdmin}
            play={play()}
            playTitle={typeof params.title === "string" ? params.title : undefined}
          />
        </Match>
      </Switch>
    </div>
  );
}

export default WebTv;
