import { useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, Match, on, Show, Switch } from "solid-js";
import { KaraokeBook } from "../components/KaraokeBook";
import { KaraokeLists } from "../components/KaraokeLists";
import { KaraokeHistory, KaraokeTop } from "../components/KaraokeStats";
import { OnlinePlayer } from "../components/OnlinePlayer";
import { OnlineSearch } from "../components/OnlineSearch";
import { OnlineSeries, type OpenSeries } from "../components/OnlineSeries";
import type { UsdbFile } from "../components/player/UsdbOffer";
import { UsdbCharts } from "../components/UsdbCharts";
import { Row, SegmentedControl } from "../components/ui";
import { useAuth } from "../context/AuthContext";
import { useI18n } from "../i18n";
import { webUrl } from "../utils/webUrl";

export function WebTv() {
  const { user } = useAuth();
  const { t } = useI18n();
  // `?tmdb=<id>&season=<n>&episode=<n>&title=<name>` opens a show, e.g. from Home;
  // `?play=<address>&title=<name>` plays a page, e.g. a karaoke file's video from USDB;
  // `?tab=karaoke` (or `web`) opens that tab, and plays the page there.
  const [params, setParams] = useSearchParams();
  const play = () => (typeof params.play === "string" ? params.play : undefined);
  type Mode = "series" | "web" | "karaoke";
  const initial = (): Mode =>
    params.tab === "karaoke" ? "karaoke" : play() || params.tab === "web" ? "web" : "series";
  const [mode, setMode] = createSignal<Mode>(initial());
  // A page to play, asked for while WebTV is open (a karaoke room's next song): in its tab.
  createEffect(
    on(
      play,
      (address) => {
        if (address) setMode(params.tab === "karaoke" ? "karaoke" : "web");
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
      list: undefined,
    });
  };
  // The Karaoke tab shows the song book, the account's karaoke lists (`?list=lists`), what
  // was sung (`?list=history`), top lists (`?list=top`) or (admins) USDB's lists (`?list=usdb`).
  type Shelf = "book" | "lists" | "history" | "top" | "usdb";
  const shelves: readonly Shelf[] = ["lists", "history", "top", "usdb"];
  const [shelf, setShelf] = createSignal<Shelf>(shelves.find((s) => s === params.list) ?? "book");
  const chooseShelf = (next: Shelf) => {
    setShelf(next);
    setParams({ list: next === "book" ? undefined : next });
  };
  // A video from the Karaoke tab plays in that tab. The list it was chosen from stays behind it
  // with its filters and songs, so closing the video (or going back) returns to the same place.
  const readVideo = () => {
    const address = play();
    const url = mode() === "karaoke" && address ? webUrl(address) : undefined;
    if (!url) return undefined;
    const title = typeof params.title === "string" ? params.title.trim() : "";
    return {
      id: url,
      url,
      title: title || url,
      kind: "page",
      availability: "unchecked" as const,
      detail: "",
      episodes: [],
    };
  };
  // The same address is the same player: a change elsewhere must not start it over.
  const karaokeVideo = createMemo(readVideo, undefined, { equals: (a, b) => a?.url === b?.url });
  let chosen: HTMLElement | null = null;
  const [usdbFile, setUsdbFile] = createSignal<{ url: string; file: UsdbFile }>();
  const singVideo = (url: string, title: string, file?: UsdbFile) => {
    setUsdbFile(file && { url, file });
    chosen = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setParams({ tab: "karaoke", play: url, title });
  };
  const closeVideo = () => setParams({ play: undefined, title: undefined }, { replace: true });
  createEffect(
    on(
      karaokeVideo,
      (video) => {
        if (video || !chosen?.isConnected) return;
        chosen.focus({ preventScroll: true });
        chosen.scrollIntoView?.({ block: "center" });
        chosen = null;
      },
      { defer: true },
    ),
  );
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
            { value: "karaoke", label: t("Karaoke") },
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
        <Match when={mode() === "karaoke"}>
          <Show when={karaokeVideo()} keyed>
            {(video) => (
              <OnlinePlayer
                source={video}
                usdbFile={usdbFile()?.url === video.url ? usdbFile()?.file : undefined}
                onClose={closeVideo}
                onPlay={(url, title) => setParams({ tab: "karaoke", play: url, title })}
              />
            )}
          </Show>
          <div style={{ display: karaokeVideo() ? "none" : undefined }}>
            <div style={{ "margin-bottom": "14px" }}>
              <SegmentedControl
                size="sm"
                ariaLabel={t("Karaoke")}
                value={shelf()}
                onChange={chooseShelf}
                options={[
                  { value: "book", label: t("Song book") },
                  { value: "lists", label: t("My lists") },
                  { value: "history", label: t("History") },
                  { value: "top", label: t("Top lists") },
                  ...(user()?.isAdmin ? [{ value: "usdb" as const, label: t("USDB lists") }] : []),
                ]}
              />
            </div>
            <Switch fallback={<KaraokeBook admin={user()?.isAdmin} onSingVideo={singVideo} />}>
              <Match when={shelf() === "lists"}>
                <KaraokeLists onSingVideo={singVideo} />
              </Match>
              <Match when={shelf() === "history"}>
                <KaraokeHistory onSingVideo={singVideo} />
              </Match>
              <Match when={shelf() === "top"}>
                <KaraokeTop onSingVideo={singVideo} />
              </Match>
              <Match when={user()?.isAdmin && shelf() === "usdb"}>
                <UsdbCharts onSingVideo={singVideo} />
              </Match>
            </Switch>
          </div>
        </Match>
      </Switch>
    </div>
  );
}

export default WebTv;
