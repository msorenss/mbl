import { useNavigate, useSearchParams } from "@solidjs/router";
import { createMemo, createSignal, For, Match, Show, Switch } from "solid-js";
import { CameraPlayer, type CameraVideo } from "../components/CameraPlayer";
import { CameraStill } from "../components/CameraStill";
import { Button, EmptyState, PageHeader, SegmentedControl, Select } from "../components/ui";
import { useAuth } from "../context/AuthContext";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import {
  type Camera,
  dayName,
  EVENT_LABELS,
  eventLabel,
  eventPicture,
  eventVideo,
  hourName,
  hourOf,
  liveVideo,
  recordedVideo,
  useCameraEvents,
  useCameraRecordings,
  useCameras,
} from "../utils/cameras";

type Tab = "live" | "events" | "recordings";

/** The home's cameras: how it looks now, what they saw and what they recorded. */
export default function Cameras() {
  const { t } = useI18n();
  const { user } = useAuth();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const { cameras, available, problem } = useCameras(() => t("The camera does not answer."));
  const [video, setVideo] = createSignal<CameraVideo>();
  const tab = (): Tab =>
    params.tab === "events" || params.tab === "recordings" ? params.tab : "live";
  return (
    <div class="cameras-page">
      <PageHeader title={t("Cameras")} />
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={available() === false}>
        <Show
          when={user()?.isAdmin}
          fallback={
            <EmptyState
              title={t("No cameras for this account")}
              text={t("An administrator connects Frigate and chooses who may see the cameras.")}
            />
          }
        >
          <EmptyState
            title={t("No cameras yet")}
            text={t(
              "Connect Frigate, the program that watches your cameras, and they show up here.",
            )}
            action={
              <Button
                variant="primary"
                onClick={() => navigate("/admin/settings?section=integrations")}
              >
                {t("Connect Frigate")}
              </Button>
            }
          />
        </Show>
      </Show>
      <Show when={available() && cameras().length > 0}>
        <SegmentedControl<Tab>
          ariaLabel={t("Cameras")}
          value={tab()}
          onChange={(next) => setParams({ tab: next === "live" ? undefined : next })}
          options={[
            { value: "live", label: t("Live") },
            { value: "events", label: t("Events") },
            { value: "recordings", label: t("Recordings") },
          ]}
        />
        <Switch>
          <Match when={tab() === "live"}>
            <div class="camera-grid">
              <For each={cameras()}>
                {(camera) => (
                  <button
                    type="button"
                    class="camera-card"
                    onClick={() => setVideo(liveVideo(camera))}
                  >
                    <CameraStill id={camera.id} height={360} every={2000} class="camera-picture" />
                    <span class="camera-name">{camera.name}</span>
                  </button>
                )}
              </For>
            </div>
          </Match>
          <Match when={tab() === "events"}>
            <Events cameras={cameras()} onPlay={setVideo} />
          </Match>
          <Match when={tab() === "recordings"}>
            <Recordings cameras={cameras()} onPlay={setVideo} />
          </Match>
        </Switch>
      </Show>
      <Show when={video()} keyed>
        {(playing) => <CameraPlayer video={playing} onClose={() => setVideo(undefined)} />}
      </Show>
    </div>
  );
}

function Events(props: { cameras: Camera[]; onPlay: (video: CameraVideo) => void }) {
  const { t } = useI18n();
  const { locale } = useTheme();
  const [camera, setCamera] = createSignal("");
  const [label, setLabel] = createSignal("");
  const filter = createMemo(() => ({ camera: camera(), label: label() }));
  const { events, more, error, loadMore } = useCameraEvents(filter, () =>
    t("The camera does not answer."),
  );
  const name = (id: string) => props.cameras.find((c) => c.id === id)?.name ?? id;
  const when = (ms: number) =>
    new Date(ms).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" });
  return (
    <>
      <div class="camera-filters">
        <Select
          label={t("Camera")}
          value={camera()}
          onChange={setCamera}
          options={[
            { value: "", label: t("All cameras") },
            ...props.cameras.map((c) => ({ value: c.id, label: c.name })),
          ]}
        />
        <Select
          label={t("What was seen")}
          value={label()}
          onChange={setLabel}
          options={[
            { value: "", label: t("Everything") },
            ...Object.keys(EVENT_LABELS).map((l) => ({ value: l, label: eventLabel(l, t) })),
          ]}
        />
      </div>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
      <Show when={events()} fallback={<Show when={!error()}>{t("Loading…")}</Show>}>
        {(list) => (
          <Show when={list().length > 0} fallback={<p>{t("Nothing seen")}</p>}>
            <div class="camera-grid">
              <For each={list()}>
                {(event) => {
                  const title = () =>
                    `${event.subLabel ?? eventLabel(event.label, t)} · ${name(event.camera)}`;
                  return (
                    <button
                      type="button"
                      class="camera-card"
                      disabled={!event.hasClip}
                      onClick={() => props.onPlay(eventVideo(event, title()))}
                    >
                      <img class="camera-picture" src={eventPicture(event)} alt="" loading="lazy" />
                      <span class="camera-name">
                        {title()}
                        <small>{when(event.start)}</small>
                      </span>
                    </button>
                  );
                }}
              </For>
            </div>
            <Show when={more()}>
              <Button variant="secondary" onClick={() => void loadMore()}>
                {t("Show more")}
              </Button>
            </Show>
          </Show>
        )}
      </Show>
    </>
  );
}

function Recordings(props: { cameras: Camera[]; onPlay: (video: CameraVideo) => void }) {
  const { t } = useI18n();
  const { locale } = useTheme();
  const [id, setId] = createSignal(props.cameras[0]?.id ?? "");
  const { days, day, setDay, hours, error } = useCameraRecordings(id, () =>
    t("The camera does not answer."),
  );
  const camera = () => props.cameras.find((c) => c.id === id());
  return (
    <>
      <div class="camera-filters">
        <Select
          label={t("Camera")}
          value={id()}
          onChange={setId}
          options={props.cameras.map((c) => ({ value: c.id, label: c.name }))}
        />
        <Show when={day() ? days() : undefined}>
          {(list) => (
            <Select
              label={t("Day")}
              value={day()}
              onChange={setDay}
              options={list().map((d) => ({ value: d.day, label: dayName(d.day, locale()) }))}
            />
          )}
        </Show>
      </div>
      <Show when={error()}>
        <p role="alert">{error()}</p>
      </Show>
      <Show when={days()?.length === 0}>
        <p>{t("Nothing recorded")}</p>
      </Show>
      <div class="camera-hours">
        <For each={hours()}>
          {(hour) => (
            <Button
              variant="secondary"
              onClick={() => {
                const from = camera();
                if (!from) return;
                const title = `${from.name} · ${dayName(day(), locale())} ${hourName(day(), hour.hour, locale())}`;
                props.onPlay(recordedVideo(from, hourOf(day(), hour.hour), title));
              }}
            >
              {hourName(day(), hour.hour, locale())}
              <Show when={hour.events > 0}>
                <small title={t("Events")}>{hour.events}</small>
              </Show>
            </Button>
          )}
        </For>
      </div>
    </>
  );
}
