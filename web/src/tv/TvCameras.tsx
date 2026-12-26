import { createEffect, createSignal, For, on, Show } from "solid-js";
import { CameraPlayer, type CameraVideo } from "../components/CameraPlayer";
import { CameraStill } from "../components/CameraStill";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import {
  eventLabel,
  eventPicture,
  eventVideo,
  liveVideo,
  useCameraEvents,
  useCameras,
} from "../utils/cameras";
import { focusElement } from "./spatialNav";
import { useTv } from "./TvShell";

/** The home's cameras with a remote: OK opens one, or plays what it saw. */
export default function TvCameras() {
  const { t } = useI18n();
  const { locale } = useTheme();
  const { screenReady } = useTv();
  const fallback = () => t("The camera does not answer.");
  const { cameras, available, problem } = useCameras(fallback);
  const { events } = useCameraEvents(() => ({}), fallback);
  const [video, setVideo] = createSignal<CameraVideo>();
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
      <Show when={events()?.some((event) => event.hasClip)}>
        <section class="tv-row">
          <h2>{t("Events")}</h2>
          <div class="tv-grid tv-videos">
            <For each={events()?.filter((event) => event.hasClip)}>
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
        </section>
      </Show>
      <Show when={video()} keyed>
        {(playing) => <CameraPlayer tv video={playing} onClose={close} />}
      </Show>
    </div>
  );
}
