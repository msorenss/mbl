import { useSearchParams } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { OnlineSearch } from "../components/OnlineSearch";
import { OnlineSeries, type OpenSeries } from "../components/OnlineSeries";
import { SegmentedControl } from "../components/ui";
import { useAuth } from "../context/AuthContext";
import { useI18n } from "../i18n";

export function WebTv() {
  const { user } = useAuth();
  const { t } = useI18n();
  const [mode, setMode] = createSignal<"series" | "web">("series");
  // `?tmdb=<id>&season=<n>&episode=<n>&title=<name>` opens a show, e.g. from Home.
  const [params] = useSearchParams();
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
          <div style={{ display: "flex", "align-items": "center", gap: "12px" }}>
            <span style={{ "font-size": "32px", "line-height": 1 }}>🌐</span>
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
          </div>
          <p style={{ margin: "6px 0 0", color: "var(--text-secondary)", "font-size": "14px" }}>
            {t("onlineDescription")}
          </p>
        </div>
      </div>

      <div style={{ "margin-bottom": "16px" }}>
        <SegmentedControl
          ariaLabel={t("How to search")}
          value={mode()}
          onChange={setMode}
          options={[
            { value: "series", label: t("By series") },
            { value: "web", label: t("Web search") },
          ]}
        />
      </div>

      <Show when={mode() === "series"} fallback={<OnlineSearch admin={user()?.isAdmin} />}>
        <OnlineSeries open={open()} />
      </Show>
    </div>
  );
}

export default WebTv;
