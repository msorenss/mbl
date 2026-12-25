import { useNavigate, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, Match, on, Show, Switch } from "solid-js";
import { KaraokeLists } from "../components/KaraokeLists";
import KaraokeRecordings from "../components/KaraokeRecordings";
import { KaraokeSearch } from "../components/KaraokeSearch";
import { KaraokeHistory, KaraokeTop } from "../components/KaraokeStats";
import { OnlinePlayer } from "../components/OnlinePlayer";
import type { UsdbFile } from "../components/player/UsdbOffer";
import { UsdbCharts } from "../components/UsdbCharts";
import { Button, Row, SegmentedControl } from "../components/ui";
import { useAuth } from "../context/AuthContext";
import { useI18n } from "../i18n";
import { cleanCode, forgetRoomWish, wishForRoom } from "../utils/karaokeRoom";
import type { ChosenSong } from "../utils/karaokeSearch";
import { videoSource } from "../utils/karaokeVideo";

type Shelf = "book" | "lists" | "history" | "top" | "recordings" | "usdb" | "rooms";
const SHELVES: readonly Shelf[] = ["lists", "history", "top", "recordings", "usdb", "rooms"];

/**
 * Everything to sing, from the library and from videos: the song book, the account's lists
 * (`?list=lists`), what was sung (`history`), top lists (`top`), recordings (`recordings`), USDB's lists (`usdb`, admins)
 * and karaoke rooms (`rooms`). `?play=<address>&title=<name>` plays a video here. A room itself
 * is at `/karaoke/<code>` (KaraokeJoin).
 */
export function Karaoke() {
  const { user } = useAuth();
  const { t } = useI18n();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();

  const shelf = (): Shelf => SHELVES.find((s) => s === params.list) ?? "book";
  const [forRoom, setForRoom] = createSignal(false);
  const chooseShelf = (next: Shelf) => {
    stopChoosing();
    setParams({ list: next === "book" ? undefined : next });
  };

  // The list a video was chosen from stays behind it with its filters and songs, so closing the
  // video (or going back) returns to the same place.
  // The same address is the same player: a change elsewhere must not start it over.
  const video = createMemo(() => videoSource(params.play, params.title), undefined, {
    equals: (a, b) => a?.url === b?.url,
  });
  let chosen: HTMLElement | null = null;
  // What the video was chosen as; not for another video played in its place.
  const [choice, setChoice] = createSignal<{ url: string; file?: UsdbFile; song?: ChosenSong }>();
  const chosenAs = (url: string) => (choice()?.url === url ? choice() : undefined);
  const singVideo = (url: string, title: string, file?: UsdbFile, song?: ChosenSong) => {
    setChoice({ url, file, song });
    chosen = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setParams({ play: url, title });
  };
  const closeVideo = () => setParams({ play: undefined, title: undefined }, { replace: true });
  createEffect(
    on(
      video,
      (playing) => {
        if (playing || !chosen?.isConnected) return;
        chosen.focus({ preventScroll: true });
        chosen.scrollIntoView?.({ block: "center" });
        chosen = null;
      },
      { defer: true },
    ),
  );

  // A room needs a song: the next one chosen in the song book opens it.
  const chooseForRoom = () => {
    chooseShelf("book");
    setForRoom(true);
  };
  function stopChoosing() {
    setForRoom(false);
    forgetRoomWish();
  }
  const beforeSing = () => {
    if (!forRoom()) return;
    setForRoom(false);
    wishForRoom();
  };

  const [code, setCode] = createSignal("");

  return (
    <div style={{ "max-width": "1100px", margin: "0 auto", padding: "16px 20px 48px" }}>
      <header
        style={{
          "margin-bottom": "20px",
          "border-bottom": "1px solid var(--border)",
          "padding-bottom": "16px",
        }}
      >
        <h1
          style={{
            margin: 0,
            "font-size": "26px",
            "font-weight": "800",
            "letter-spacing": "-0.5px",
          }}
        >
          {t("Karaoke")}
        </h1>
        <p style={{ margin: "6px 0 0", color: "var(--text-secondary)", "font-size": "14px" }}>
          {t("Videos and songs from your library to sing, alone or together.")}
        </p>
      </header>

      <Show when={video()} keyed>
        {(source) => (
          <OnlinePlayer
            source={source}
            usdbFile={chosenAs(source.url)?.file}
            song={chosenAs(source.url)?.song}
            onClose={closeVideo}
            onPlay={(url, title) => setParams({ play: url, title })}
          />
        )}
      </Show>

      <div style={{ display: video() ? "none" : undefined }}>
        <div style={{ "margin-bottom": "16px" }}>
          <SegmentedControl
            ariaLabel={t("Karaoke")}
            value={shelf()}
            onChange={chooseShelf}
            options={[
              { value: "book", label: t("Song book") },
              { value: "lists", label: t("My lists") },
              { value: "history", label: t("History") },
              { value: "top", label: t("Top lists") },
              { value: "recordings", label: t("Recordings") },
              ...(user()?.isAdmin ? [{ value: "usdb" as const, label: t("USDB lists") }] : []),
              { value: "rooms", label: t("Rooms") },
            ]}
          />
        </div>
        <Show when={forRoom()}>
          <Row gap={3} align="center" style={{ "margin-bottom": "14px", "flex-wrap": "wrap" }}>
            <p role="status" style={{ margin: 0, "font-weight": "600" }}>
              {t("Choose the first song. The room opens with it.")}
            </p>
            <Button variant="ghost" size="sm" onClick={stopChoosing}>
              {t("Cancel")}
            </Button>
          </Row>
        </Show>
        <Switch
          fallback={
            <KaraokeSearch admin={user()?.isAdmin} onSing={beforeSing} onSingVideo={singVideo} />
          }
        >
          <Match when={shelf() === "lists"}>
            <KaraokeLists onSingVideo={singVideo} />
          </Match>
          <Match when={shelf() === "history"}>
            <KaraokeHistory onSingVideo={singVideo} />
          </Match>
          <Match when={shelf() === "top"}>
            <KaraokeTop onSingVideo={singVideo} />
          </Match>
          <Match when={shelf() === "recordings"}>
            <KaraokeRecordings admin={user()?.isAdmin} />
          </Match>
          <Match when={user()?.isAdmin && shelf() === "usdb"}>
            <UsdbCharts onSingVideo={singVideo} />
          </Match>
          <Match when={shelf() === "rooms"}>
            <div class="mbl-karaoke-rooms">
              <section>
                <h2>{t("Join a room")}</h2>
                <p>{t("Enter the code shown on the TV.")}</p>
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    if (code().length >= 4) navigate(`/karaoke/${code()}`);
                  }}
                >
                  <input
                    aria-label={t("Room code")}
                    value={code()}
                    onInput={(e) => setCode(cleanCode(e.currentTarget.value))}
                    maxLength={8}
                    autocomplete="off"
                    autocapitalize="characters"
                    inputMode="text"
                  />
                  <Button type="submit" variant="primary" disabled={code().length < 4}>
                    {t("Join")}
                  </Button>
                </form>
              </section>
              <section>
                <h2>{t("Open a room")}</h2>
                <p>
                  {t(
                    "This device plays the music and shows a code. Phones join with it, follow the lyrics and sing for points.",
                  )}
                </p>
                <Button onClick={chooseForRoom}>{t("Choose a song")}</Button>
              </section>
            </div>
          </Match>
        </Switch>
      </div>
    </div>
  );
}

export default Karaoke;
