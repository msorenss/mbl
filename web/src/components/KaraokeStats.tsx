import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { teamName } from "../utils/karaokeRoom";
import { LEVEL_NAMES } from "../utils/karaokeScore";
import { Button, EmptyState, SegmentedControl } from "./ui";

export type HistorySong = components["schemas"]["KaraokeHistorySong"];
type TopSong = components["schemas"]["KaraokeTopSong"];
type Period = components["schemas"]["KaraokeTopPeriod"];

/** One evening in a room: its songs in the order they were sung, the latest first. */
export interface RoomEvening {
  key: string;
  room: string;
  startedAtMs: number;
  songs: HistorySong[];
}

/** The history split by room: a room is its code and when it started. */
export function byRoom(songs: HistorySong[]): RoomEvening[] {
  const out: RoomEvening[] = [];
  for (const song of songs) {
    const key = `${song.room}:${song.roomStartedAtMs}`;
    const last = out[out.length - 1];
    if (last?.key === key) last.songs.push(song);
    else out.push({ key, room: song.room, startedAtMs: song.roomStartedAtMs, songs: [song] });
  }
  return out;
}

const when = (ms: number) =>
  new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

const muted = { color: "var(--text-secondary)", "font-size": "13px" } as const;
const row = {
  display: "flex",
  gap: "12px",
  "align-items": "center",
  padding: "8px 0",
  "border-bottom": "1px solid var(--border)",
} as const;

type SingSong = { itemId?: number | null; url?: string | null; title: string };

function useSing(onSingVideo: (url: string, title: string) => void) {
  const { playItem } = usePlayer();
  return (song: SingSong) => {
    if (song.itemId != null) playItem({ itemId: song.itemId, title: song.title, karaoke: true });
    else if (song.url) onSingVideo(song.url, song.title);
  };
}

/**
 * Karaoke K7 Y6d: the songs sung in rooms the account was in, by room and evening, with who
 * sang and their score.
 */
export function KaraokeHistory(props: { onSingVideo: (url: string, title: string) => void }) {
  const { t } = useI18n();
  const sing = useSing(props.onSingVideo);
  const [songs, setSongs] = createSignal<HistorySong[]>([]);
  const [next, setNext] = createSignal<number | undefined>();
  const [error, setError] = createSignal("");
  const [loading, setLoading] = createSignal(false);

  const load = async (before?: number) => {
    setLoading(true);
    setError("");
    const res = await client
      .GET("/api/v1/karaoke/history", { params: { query: { before } } })
      .catch(() => undefined);
    setLoading(false);
    if (!res?.data || !Array.isArray(res.data.songs)) {
      setError(apiErrorMessage(res?.error, t("Could not read the karaoke history.")));
      return;
    }
    const page = res.data;
    setSongs((previous) => (before == null ? page.songs : [...previous, ...page.songs]));
    setNext(page.next ?? undefined);
  };
  void load();

  return (
    <section aria-label={t("History")}>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger, #f87171)" }}>
          {error()}
        </p>
      </Show>
      <Show
        when={songs().length > 0}
        fallback={
          <EmptyState
            title={t("History")}
            text={loading() ? undefined : t("Songs you sing in a karaoke room show up here.")}
            loading={loading()}
          />
        }
      >
        <For each={byRoom(songs())}>
          {(evening) => (
            <div style={{ "margin-bottom": "18px" }}>
              <h3 style={{ margin: "0 0 4px", "font-size": "15px" }}>
                {t("Room")} {evening.room} · {when(evening.startedAtMs)}
              </h3>
              <ul style={{ margin: 0, padding: 0, "list-style": "none" }}>
                <For each={evening.songs}>
                  {(song) => (
                    <li style={row}>
                      <div style={{ flex: "1 1 auto", "min-width": "0" }}>
                        <div style={{ "font-weight": "600", "overflow-wrap": "anywhere" }}>
                          {song.title}
                        </div>
                        <div style={muted}>
                          {[
                            when(song.sungAtMs),
                            ...(song.teams ?? []).map((x) => `${t(teamName(x.id))} ${x.score}`),
                            ...song.singers
                              .filter((s) => s.score > 0)
                              .map((s) =>
                                s.level && s.level !== "normal"
                                  ? `${s.name} ${s.score} (${t(LEVEL_NAMES[s.level])})`
                                  : `${s.name} ${s.score}`,
                              ),
                          ].join(" · ")}
                        </div>
                      </div>
                      <Show when={song.itemId != null || song.url}>
                        <Button size="sm" variant="secondary" onClick={() => sing(song)}>
                          {t("Sing")}
                        </Button>
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
            </div>
          )}
        </For>
        <Show when={next() != null}>
          <Button variant="ghost" size="sm" disabled={loading()} onClick={() => void load(next())}>
            {t("Show more")}
          </Button>
        </Show>
      </Show>
    </section>
  );
}

function SongTable(props: {
  title: string;
  songs: TopSong[];
  times: string;
  onSing: (song: TopSong) => void;
}) {
  const { t } = useI18n();
  return (
    <div style={{ flex: "1 1 300px", "min-width": "0" }}>
      <h3 style={{ margin: "0 0 4px", "font-size": "15px" }}>{props.title}</h3>
      <Show when={props.songs.length > 0} fallback={<p style={muted}>{t("No songs yet")}</p>}>
        <ol style={{ margin: 0, padding: 0, "list-style": "none" }}>
          <For each={props.songs}>
            {(song, index) => (
              <li style={row}>
                <span style={{ ...muted, width: "1.8em", "text-align": "right" }}>
                  {index() + 1}
                </span>
                <div style={{ flex: "1 1 auto", "min-width": "0" }}>
                  <div style={{ "font-weight": "600", "overflow-wrap": "anywhere" }}>
                    {song.title}
                  </div>
                  <div style={muted}>
                    {props.times} {song.times} · {t("Best")} {song.best}
                  </div>
                </div>
                <Button size="sm" variant="secondary" onClick={() => props.onSing(song)}>
                  {t("Sing")}
                </Button>
              </li>
            )}
          </For>
        </ol>
      </Show>
    </div>
  );
}

/**
 * Karaoke K7 Y6d: top lists over a week, a month or all time: the best singers by average
 * score, the most sung songs and the account's own best per song.
 */
export function KaraokeTop(props: { onSingVideo: (url: string, title: string) => void }) {
  const { t } = useI18n();
  const sing = useSing(props.onSingVideo);
  const [period, setPeriod] = createSignal<Period>("month");
  const [top] = createResource(period, async (p) => {
    const res = await client
      .GET("/api/v1/karaoke/top", { params: { query: { period: p } } })
      .catch(() => undefined);
    if (!res?.data || !Array.isArray(res.data.singers)) {
      throw new Error(apiErrorMessage(res?.error, t("Could not read the top lists.")));
    }
    return res.data;
  });

  return (
    <section aria-label={t("Top lists")}>
      <div style={{ "margin-bottom": "12px" }}>
        <SegmentedControl
          size="sm"
          ariaLabel={t("Period")}
          value={period()}
          onChange={setPeriod}
          options={[
            { value: "week", label: t("This week") },
            { value: "month", label: t("This month") },
            { value: "all", label: t("All time") },
          ]}
        />
      </div>
      <Show when={top.error}>
        <p role="alert" style={{ color: "var(--danger, #f87171)" }}>
          {(top.error as Error).message}
        </p>
      </Show>
      <Show when={top()} fallback={<EmptyState title={t("Top lists")} loading={top.loading} />}>
        {(data) => (
          <div style={{ display: "flex", gap: "24px", "flex-wrap": "wrap" }}>
            <div style={{ flex: "1 1 260px", "min-width": "0" }}>
              <h3 style={{ margin: "0 0 4px", "font-size": "15px" }}>{t("Best singers")}</h3>
              <Show
                when={data().singers.length > 0}
                fallback={<p style={muted}>{t("No one has sung yet")}</p>}
              >
                <ol style={{ margin: 0, padding: 0, "list-style": "none" }}>
                  <For each={data().singers}>
                    {(singer, index) => (
                      <li style={row}>
                        <span style={{ ...muted, width: "1.8em", "text-align": "right" }}>
                          {index() + 1}
                        </span>
                        <div style={{ flex: "1 1 auto", "min-width": "0" }}>
                          <div
                            style={{
                              "font-weight": singer.mine ? "800" : "600",
                              "overflow-wrap": "anywhere",
                            }}
                          >
                            {singer.name}
                          </div>
                          <div style={muted}>
                            {t("Average")} {singer.average} · {t("Best")} {singer.best} ·{" "}
                            {t("Songs")} {singer.songs}
                          </div>
                        </div>
                      </li>
                    )}
                  </For>
                </ol>
              </Show>
            </div>
            <SongTable
              title={t("Most sung")}
              times={t("Times sung")}
              songs={data().songs}
              onSing={sing}
            />
            <SongTable
              title={t("My best songs")}
              times={t("Times sung")}
              songs={data().mine}
              onSing={sing}
            />
          </div>
        )}
      </Show>
    </section>
  );
}
