import { createEffect, createResource, createSignal, For, on, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { type BadgeLabel, BadgeList, notesLabels } from "./KaraokeMarks";
import type { UsdbFile } from "./player/UsdbOffer";
import { Button, EmptyState, Select } from "./ui";

export type ChartSong = components["schemas"]["UsdbChartSong"];
type Order = components["schemas"]["UsdbChartOrder"];

/** USDB's language names (as it writes them), shown in the language's own name. */
const LANGUAGES: [string, string][] = [
  ["English", "English"],
  ["German", "Deutsch"],
  ["Swedish", "Svenska"],
  ["Norwegian", "Norsk"],
  ["Danish", "Dansk"],
  ["Finnish", "Suomi"],
  ["French", "Français"],
  ["Spanish", "Español"],
  ["Italian", "Italiano"],
  ["Dutch", "Nederlands"],
  ["Polish", "Polski"],
  ["Portuguese", "Português"],
  ["Japanese", "日本語"],
  ["Korean", "한국어"],
];

/** The facts USDB gives about a song: edition, golden notes, rating and views. */
export function chartLabels(t: (s: string) => string, song: ChartSong): BadgeLabel[] {
  const out: BadgeLabel[] = [];
  if (song.trackNotes) out.push(...notesLabels(t, song.trackNotes));
  else if (song.edition)
    out.push({ text: song.edition, title: t("The game or pack the karaoke file comes from") });
  if (song.trackId != null)
    out.push({ text: t("In your library"), title: t("A track with this artist and title") });
  if (song.golden) out.push({ text: t("Golden notes"), title: t("Notes that give extra points") });
  if (song.rating != null)
    out.push({ text: `★ ${(song.rating / 2).toFixed(1)}`, title: t("Rating on USDB") });
  out.push({ text: t(`${song.views} views`), title: t("Views on USDB") });
  return out;
}

/**
 * Karaoke K7 Y6e: USDB's own lists (most viewed, best rated, latest), in a language or from
 * an edition such as SingStar, marked with what MBL has: a track in the library, its karaoke
 * file and the video USDB names. Admins only: the server uses their USDB account.
 */
export function UsdbCharts(props: {
  /** `file`: the row's song, when the video does not have its karaoke file yet. */
  onSingVideo: (url: string, title: string, file?: UsdbFile) => void;
}) {
  const { t } = useI18n();
  const { playItem } = usePlayer();
  const [settings] = createResource(async () => {
    const res = await client.GET("/api/v1/system/usdb").catch(() => undefined);
    return res?.data;
  });
  const [order, setOrder] = createSignal<Order>("views");
  const [language, setLanguage] = createSignal("");
  const [edition, setEdition] = createSignal("");
  const [songs, setSongs] = createSignal<ChartSong[]>([]);
  const [more, setMore] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notes, setNotes] = createSignal<Record<number, string>>({});
  let turn = 0;

  const load = async (start = 0) => {
    const mine = ++turn;
    setLoading(true);
    setError("");
    const res = await client
      .GET("/api/v1/karaoke/usdb/chart", {
        params: {
          query: {
            order: order(),
            language: language() || undefined,
            edition: edition().trim() || undefined,
            start,
          },
        },
      })
      .catch(() => undefined);
    if (mine !== turn) return;
    setLoading(false);
    if (!res?.data) {
      setError(apiErrorMessage(res?.error, t("Could not read USDB's list.")));
      return;
    }
    const page = res.data;
    setSongs((previous) => (start === 0 ? page.songs : [...previous, ...page.songs]));
    setMore(page.more);
  };
  // The first list once USDB is known to be set up.
  createEffect(
    on(
      () => settings()?.configured,
      (configured) => {
        if (configured) void load();
      },
    ),
  );

  const update = (id: number, change: Partial<ChartSong>) =>
    setSongs((list) => list.map((s) => (s.id === id ? { ...s, ...change } : s)));
  const note = (id: number, text: string) => setNotes((n) => ({ ...n, [id]: text }));
  const name = (song: ChartSong) => `${song.artist} – ${song.title}`;

  const sing = (song: ChartSong) => {
    if (song.trackId == null) return;
    playItem({ itemId: song.trackId, title: song.title, subtitle: song.artist, karaoke: true });
  };
  const useFile = async (song: ChartSong) => {
    if (song.trackId == null) return;
    const res = await client
      .POST("/api/v1/items/{id}/karaoke/usdb", {
        params: { path: { id: song.trackId } },
        body: { songId: song.id },
      })
      .catch(() => undefined);
    if (!res?.data) {
      note(song.id, apiErrorMessage(res?.error, t("Could not save the karaoke file.")));
      return;
    }
    update(song.id, { trackNotes: { source: "usdb", usdbId: song.id }, trackHasThis: true });
    note(song.id, "");
  };
  const findVideo = async (song: ChartSong) => {
    const res = await client
      .GET("/api/v1/karaoke/usdb/{id}/videos", { params: { path: { id: song.id } } })
      .catch(() => undefined);
    const first = res?.data?.[0];
    if (!first) {
      note(song.id, res?.data ? t("USDB names no video for this song") : t("Could not ask USDB"));
      return;
    }
    update(song.id, { videoUrl: `https://www.youtube.com/watch?v=${first}` });
  };

  const field = {
    padding: "8px 10px",
    "border-radius": "var(--radius-md)",
    border: "1px solid var(--border)",
    background: "var(--bg-surface)",
    color: "var(--text-primary)",
    "font-size": "14px",
    "min-width": "0",
  } as const;

  return (
    <section aria-label={t("USDB lists")}>
      <Show
        when={settings()?.configured !== false}
        fallback={
          <EmptyState
            title={t("USDB lists")}
            text={t(
              "Add your USDB account under Server settings, Libraries & metadata, to see USDB's lists here.",
            )}
          />
        }
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void load();
          }}
          style={{
            display: "flex",
            gap: "10px",
            "flex-wrap": "wrap",
            "align-items": "center",
            "margin-bottom": "12px",
          }}
        >
          <Select
            size="sm"
            aria-label={t("List")}
            value={order()}
            onChange={(e) => {
              setOrder(e.currentTarget.value as Order);
              void load();
            }}
            options={[
              { value: "views", label: t("Most viewed") },
              { value: "rating", label: t("Best rated") },
              { value: "latest", label: t("Latest") },
            ]}
          />
          <Select
            size="sm"
            aria-label={t("Language")}
            value={language()}
            onChange={(e) => {
              setLanguage(e.currentTarget.value);
              void load();
            }}
            options={[
              { value: "", label: t("Any language") },
              ...LANGUAGES.map(([value, label]) => ({ value, label })),
            ]}
          />
          <input
            type="search"
            aria-label={t("Edition")}
            placeholder={t("Edition, e.g. SingStar")}
            value={edition()}
            maxlength={100}
            onInput={(e) => setEdition(e.currentTarget.value)}
            style={{ ...field, flex: "1 1 180px" }}
          />
          <Button size="sm" type="submit" disabled={loading()}>
            {t("Show list")}
          </Button>
        </form>

        <Show when={error()}>
          <p role="alert" style={{ color: "var(--danger, #f87171)" }}>
            {error()}
          </p>
        </Show>
        <Show
          when={songs().length > 0}
          fallback={
            <EmptyState
              title={loading() ? t("USDB lists") : t("No songs match")}
              loading={loading()}
            />
          }
        >
          <ol style={{ margin: 0, padding: 0, "list-style": "none" }}>
            <For each={songs()}>
              {(song, index) => (
                <li
                  style={{
                    display: "flex",
                    gap: "12px",
                    "align-items": "center",
                    padding: "10px 0",
                    "border-bottom": "1px solid var(--border)",
                  }}
                >
                  <span
                    style={{
                      width: "2.5em",
                      "text-align": "right",
                      color: "var(--text-secondary)",
                      "font-variant-numeric": "tabular-nums",
                    }}
                  >
                    {index() + 1}
                  </span>
                  <div style={{ flex: "1 1 auto", "min-width": "0" }}>
                    <div style={{ "font-weight": "600", "overflow-wrap": "anywhere" }}>
                      {song.title}
                    </div>
                    <div
                      style={{
                        color: "var(--text-secondary)",
                        "font-size": "13px",
                        margin: "2px 0 6px",
                      }}
                    >
                      {[song.artist, song.language, song.year].filter(Boolean).join(" · ")}
                    </div>
                    <BadgeList labels={chartLabels(t, song)} />
                    <Show when={notes()[song.id]}>
                      <p style={{ margin: "6px 0 0", "font-size": "13px" }}>{notes()[song.id]}</p>
                    </Show>
                  </div>
                  <div style={{ display: "flex", gap: "6px", "flex-wrap": "wrap" }}>
                    <Show when={song.trackId != null && song.trackNotes}>
                      <Button size="sm" onClick={() => sing(song)}>
                        {t("Sing")}
                      </Button>
                    </Show>
                    <Show when={song.trackId != null && !song.trackNotes}>
                      <Button size="sm" variant="secondary" onClick={() => void useFile(song)}>
                        {t("Use this file")}
                      </Button>
                    </Show>
                    <Show when={song.videoUrl}>
                      {(url) => (
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={() =>
                            props.onSingVideo(
                              url(),
                              name(song),
                              // MBL fetches the file itself when that is turned on.
                              song.videoHasThis || settings()?.automatic
                                ? undefined
                                : {
                                    id: song.id,
                                    name: name(song),
                                    edition: song.edition,
                                    onSaved: () => update(song.id, { videoHasThis: true }),
                                  },
                            )
                          }
                        >
                          {t("Play video")}
                        </Button>
                      )}
                    </Show>
                    <Show when={song.trackId == null && !song.videoUrl}>
                      <Button size="sm" variant="ghost" onClick={() => void findVideo(song)}>
                        {t("Find video")}
                      </Button>
                    </Show>
                  </div>
                </li>
              )}
            </For>
          </ol>
          <Show when={more()}>
            <div style={{ "margin-top": "12px" }}>
              <Button
                variant="ghost"
                size="sm"
                disabled={loading()}
                onClick={() => void load(songs().length)}
              >
                {t("Show more")}
              </Button>
            </div>
          </Show>
        </Show>
      </Show>
    </section>
  );
}
