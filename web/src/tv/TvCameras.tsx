import { createEffect, createSignal, For, on, Show } from "solid-js";
import { CameraPlayer, type CameraVideo } from "../components/CameraPlayer";
import { CameraStill } from "../components/CameraStill";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import {
  type Camera,
  dayName,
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
import { focusElement } from "./spatialNav";
import { useTv } from "./TvShell";

/** The home's cameras with a remote: OK opens one, or plays what it saw or recorded. */
export default function TvCameras() {
  const { t } = useI18n();
  const { locale } = useTheme();
  const { screenReady } = useTv();
  const fallback = () => t("The camera does not answer.");
  const { cameras, available, problem } = useCameras(fallback);
  const { events } = useCameraEvents(() => ({}), fallback);
  const [video, setVideo] = createSignal<CameraVideo>();
  const [view, setView] = createSignal<"events" | "recordings">("events");
  const clips = () => events()?.filter((event) => event.hasClip) ?? [];
  let from: HTMLElement | null = null;
  const play = (next: CameraVideo) => {
    from = document.activeElement as HTMLElement | null;
    // The focus must not stay on a card under the picture.
    from?.blur();
    setVideo(next);
  };
  const close = () => {
    setVideo(undefined);
    if (from && document.contains(from)) focusElement(from);
    else screenReady();
  };
  createEffect(on([cameras, events], () => !video() && screenReady()));
  const name = (id: string) => cameras().find((c) => c.id === id)?.name ?? id;
  const when = (ms: number) =>
    new Date(ms).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" });
  return (
    <div>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <Show when={available() === false}>
        <p class="tv-note">{t("No cameras for this account")}</p>
      </Show>
      <Show when={cameras().length > 0}>
        <section class="tv-row">
          <h2>{t("Cameras")}</h2>
          <div class="tv-grid tv-videos">
            <For each={cameras()}>
              {(camera) => (
                <button
                  type="button"
                  class="tv-wide"
                  data-tv-focus
                  data-tv-key={`camera-${camera.id}`}
                  onClick={() => play(liveVideo(camera))}
                >
                  <CameraStill id={camera.id} height={360} every={2000} class="tv-art" />
                  <div class="tv-caption">
                    <span class="title">{camera.name}</span>
                  </div>
                </button>
              )}
            </For>
          </div>
        </section>
      </Show>
      <Show when={cameras().length > 0}>
        <section class="tv-row">
          <fieldset class="tv-actions tv-sort" aria-label={t("Cameras")}>
            <For each={["events", "recordings"] as const}>
              {(choice) => (
                <button
                  type="button"
                  class="tv-button"
                  classList={{ primary: view() === choice }}
                  aria-pressed={view() === choice}
                  data-tv-focus
                  data-tv-key={`view-${choice}`}
                  onClick={() => setView(choice)}
                >
                  {choice === "events" ? t("Events") : t("Recordings")}
                </button>
              )}
            </For>
          </fieldset>
          <Show
            when={view() === "events"}
            fallback={<Recordings cameras={cameras()} onPlay={play} />}
          >
            <Show when={events() && clips().length === 0}>
              <p class="tv-note">{t("Nothing seen")}</p>
            </Show>
            <div class="tv-grid tv-videos">
              <For each={clips()}>
                {(event) => {
                  const title = () =>
                    `${event.subLabel ?? eventLabel(event.label, t)} · ${name(event.camera)}`;
                  return (
                    <button
                      type="button"
                      class="tv-wide"
                      data-tv-focus
                      data-tv-key={`event-${event.id}`}
                      onClick={() => play(eventVideo(event, title()))}
                    >
                      <img class="tv-art" src={eventPicture(event)} alt="" loading="lazy" />
                      <div class="tv-caption">
                        <span class="title">{title()}</span>
                        <span class="meta">{when(event.start)}</span>
                      </div>
                    </button>
                  );
                }}
              </For>
            </div>
          </Show>
        </section>
      </Show>
      <Show when={video()} keyed>
        {(playing) => <CameraPlayer tv video={playing} onClose={close} />}
      </Show>
    </div>
  );
}

/** What a camera recorded: choose the camera and the day, and OK on an hour plays it. */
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
      <Show when={props.cameras.length > 1}>
        <fieldset class="tv-actions tv-sort" aria-label={t("Camera")}>
          <For each={props.cameras}>
            {(choice) => (
              <button
                type="button"
                class="tv-button"
                classList={{ primary: id() === choice.id }}
                aria-pressed={id() === choice.id}
                data-tv-focus
                data-tv-key={`recorded-${choice.id}`}
                onClick={() => setId(choice.id)}
              >
                {choice.name}
              </button>
            )}
          </For>
        </fieldset>
      </Show>
      <Show when={error()}>
        <p class="tv-note" role="alert">
          {error()}
        </p>
      </Show>
      <Show when={!days() && !error()}>
        <p class="tv-note" role="status">
          {t("Loading…")}
        </p>
      </Show>
      <Show when={days()?.length === 0}>
        <p class="tv-note">{t("Nothing recorded")}</p>
      </Show>
      <fieldset class="tv-actions tv-sort" aria-label={t("Day")}>
        <For each={days()}>
          {(choice) => (
            <button
              type="button"
              class="tv-button"
              classList={{ primary: day() === choice.day }}
              aria-pressed={day() === choice.day}
              data-tv-focus
              data-tv-key={`day-${choice.day}`}
              onClick={() => setDay(choice.day)}
            >
              {dayName(choice.day, locale())}
            </button>
          )}
        </For>
      </fieldset>
      <div class="tv-actions tv-hours">
        <For each={hours()}>
          {(hour) => (
            <button
              type="button"
              class="tv-button"
              data-tv-focus
              data-tv-key={`hour-${hour.hour}`}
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
            </button>
          )}
        </For>
      </div>
    </>
  );
}
