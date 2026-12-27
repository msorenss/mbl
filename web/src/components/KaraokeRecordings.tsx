import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import { useI18n } from "../i18n";
import { type KaraokeRecording, recordingUrl } from "../utils/karaokeRecordings";
import { clockText } from "../utils/karaokeRoom";
import KaraokeOverSong from "./KaraokeOverSong";
import { size } from "./SeparatedVideos";
import { Button, EmptyState, SegmentedControl } from "./ui";

type Scope = "mine" | "shared";

const muted = { color: "var(--text-secondary)", "font-size": "13px" };
/** Megabytes per account to choose from. */
const LIMITS = [100, 250, 500, 1000, 2000, 5000, 10_000];

/** Administrators: how much each account may keep, or no recordings at all. */
function RecordingLimit(props: { onChange: () => void }) {
  const { t } = useI18n();
  const [problem, setProblem] = createSignal("");
  const [settings, { mutate }] = createResource(
    async () => (await client.GET("/api/v1/karaoke/recordings/settings")).data,
  );
  const change = async (limitMb: number) => {
    setProblem("");
    const res = await client.PUT("/api/v1/karaoke/recordings/settings", { body: { limitMb } });
    if (!res.data) {
      setProblem(apiErrorMessage(res.error, t("Could not save the setting.")));
      return;
    }
    mutate(res.data);
    props.onChange();
  };
  return (
    <Show when={settings()}>
      {(s) => (
        <div style={{ margin: "20px 0 0" }}>
          <label style={{ ...muted, display: "flex", gap: "8px", "align-items": "center" }}>
            <span>{t("Space for each account's recordings")}</span>
            <select
              value={s().limitMb}
              onChange={(e) => void change(Number(e.currentTarget.value))}
            >
              <option value={0}>{t("Off")}</option>
              <For
                each={Array.from(new Set([...LIMITS, s().limitMb]))
                  .filter((mb) => mb > 0)
                  .sort((a, b) => a - b)}
              >
                {(mb) => <option value={mb}>{mb >= 1000 ? `${mb / 1000} GB` : `${mb} MB`}</option>}
              </For>
            </select>
          </label>
          <Show when={problem()}>
            <p role="alert">{problem()}</p>
          </Show>
        </div>
      )}
    </Show>
  );
}

/** Karaoke → Recordings: what the account recorded, and what others on the server share. */
export default function KaraokeRecordings(props: { admin?: boolean }) {
  const { t } = useI18n();
  const [scope, setScope] = createSignal<Scope>("mine");
  const [problem, setProblem] = createSignal("");
  const [playing, setPlaying] = createSignal<number | null>(null);
  const [list, { refetch, mutate }] = createResource(scope, async (which) => {
    const res = await client
      .GET("/api/v1/karaoke/recordings", { params: { query: { scope: which } } })
      .catch(() => undefined);
    if (!res?.data || !Array.isArray(res.data.recordings))
      throw new Error(apiErrorMessage(res?.error, t("Could not read the recordings.")));
    return res.data;
  });

  const share = async (recording: KaraokeRecording, shared: boolean) => {
    setProblem("");
    const res = await client.PATCH("/api/v1/karaoke/recordings/{id}", {
      params: { path: { id: recording.id } },
      body: { shared },
    });
    if (!res.data) setProblem(apiErrorMessage(res.error, t("Could not change the recording.")));
    void refetch();
  };
  const remove = async (recording: KaraokeRecording) => {
    if (!window.confirm(t("Delete this recording? It cannot be brought back."))) return;
    setProblem("");
    // Let go of the file first: Windows does not delete one that is being played.
    setPlaying(null);
    const res = await client.DELETE("/api/v1/karaoke/recordings/{id}", {
      params: { path: { id: recording.id } },
    });
    if (res.error) setProblem(apiErrorMessage(res.error, t("Could not delete the recording.")));
    else
      mutate(
        (now) => now && { ...now, recordings: now.recordings.filter((r) => r.id !== recording.id) },
      );
    void refetch();
  };

  return (
    <section aria-label={t("Recordings")}>
      <SegmentedControl
        size="sm"
        ariaLabel={t("Recordings")}
        value={scope()}
        onChange={(next: Scope) => {
          setPlaying(null);
          setScope(next);
        }}
        options={[
          { value: "mine", label: t("My recordings") },
          { value: "shared", label: t("Shared on this server") },
        ]}
      />
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={list.error}>
        <p role="alert">{(list.error as Error).message}</p>
      </Show>
      <Show
        when={!list.error && list.latest}
        fallback={
          <Show when={!list.error}>
            <EmptyState title={t("Recordings")} loading />
          </Show>
        }
      >
        {(data) => (
          <>
            <p style={muted}>
              {scope() === "shared"
                ? t("Recordings of songs you can open.")
                : data().maxBytes === 0
                  ? t("Recordings are turned off on this server.")
                  : t(
                      "Press Record in the karaoke view. Only you hear a recording until you share it.",
                    )}
            </p>
            <Show when={scope() === "mine" && data().maxBytes > 0}>
              <p style={muted}>{`${size(data().usedBytes)} / ${size(data().maxBytes)}`}</p>
            </Show>
            <Show
              when={data().recordings.length > 0}
              fallback={<EmptyState title={t("No recordings yet")} />}
            >
              <ul class="mbl-karaoke-recordings">
                <For each={data().recordings}>
                  {(recording) => (
                    <li>
                      <div>
                        <strong>
                          {[recording.artist, recording.title].filter(Boolean).join(" – ")}
                        </strong>
                        <div style={muted}>
                          {[
                            recording.mine ? undefined : recording.ownerName,
                            new Date(recording.createdAt).toLocaleString(undefined, {
                              dateStyle: "medium",
                              timeStyle: "short",
                            }),
                            clockText(recording.durationMs),
                            recording.score ? `🎤 ${recording.score.toLocaleString()}` : undefined,
                          ]
                            .filter(Boolean)
                            .join(" · ")}
                        </div>
                      </div>
                      <div class="mbl-karaoke-recording-actions">
                        <Show when={recording.mine}>
                          <label>
                            <input
                              type="checkbox"
                              checked={recording.shared}
                              onChange={(e) => void share(recording, e.currentTarget.checked)}
                            />{" "}
                            <span>{t("Share")}</span>
                          </label>
                        </Show>
                        <Button size="sm" onClick={() => setPlaying(recording.id)}>
                          {t("Listen")}
                        </Button>
                        <a
                          class="mbl-karaoke-app-link"
                          href={recordingUrl(recording, true)}
                          download=""
                        >
                          {t("Download")}
                        </a>
                        <Show when={recording.mine || props.admin}>
                          <Button variant="ghost" size="sm" onClick={() => void remove(recording)}>
                            {t("Delete")}
                          </Button>
                        </Show>
                      </div>
                      <Show when={playing() === recording.id}>
                        <Show
                          when={!recording.withMusic && (recording.itemId > 0 || recording.songKey)}
                          fallback={
                            // biome-ignore lint/a11y/useMediaCaption: a singer's own recording has no captions
                            <audio controls autoplay src={recordingUrl(recording)} />
                          }
                        >
                          <KaraokeOverSong recording={recording} />
                        </Show>
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </>
        )}
      </Show>
      <Show when={props.admin}>
        <RecordingLimit onChange={() => void refetch()} />
      </Show>
    </section>
  );
}
