import { createSignal, For, onCleanup, Show } from "solid-js";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import { clockAt, clockText, gapsIn, type RecordedPart } from "../utils/recordingClock";
import { formatClock } from "../utils/time";

type Props = {
  video: HTMLVideoElement;
  parts: RecordedPart[];
  /** A remote seeks with its arrows, so there is nothing to press here. */
  tv?: boolean;
  onFullScreen: () => void;
};

/** Drawn, as the signs for sound and full screen are missing from the fonts of some devices. */
const Icon = (props: { path: string }) => (
  <svg viewBox="0 0 24 24" width="22" height="22" fill="currentColor" aria-hidden="true">
    <path d={props.path} />
  </svg>
);

/** The controls of a recording: like the browser's own, but they show what time it was. */
export function CameraTimeline(props: Props) {
  const { t } = useI18n();
  const { locale } = useTheme();
  const video = props.video;
  const read = () => ({
    position: video.currentTime * 1000,
    length: Number.isFinite(video.duration) ? video.duration * 1000 : 0,
    paused: video.paused,
    muted: video.muted,
    volume: video.muted ? 0 : video.volume,
  });
  const [now, setNow] = createSignal(read());
  const [pointed, setPointed] = createSignal<number>();
  const update = () => setNow(read());
  const heard = ["timeupdate", "seeking", "durationchange", "play", "pause", "volumechange"];
  for (const name of heard) video.addEventListener(name, update);
  onCleanup(() => {
    for (const name of heard) video.removeEventListener(name, update);
  });
  const time = (position: number) => {
    const at = clockAt(props.parts, position);
    return at === undefined ? "" : clockText(at, locale());
  };
  const share = (position: number) =>
    `${Math.min(100, Math.max(0, (position / (now().length || 1)) * 100))}%`;
  return (
    <div class="camera-timeline" classList={{ "camera-timeline-tv": props.tv }}>
      <Show when={!props.tv}>
        <button
          type="button"
          aria-label={now().paused ? t("Play") : t("Pause")}
          onClick={() => {
            if (video.paused) void video.play().catch(() => undefined);
            else video.pause();
          }}
        >
          <Icon path={now().paused ? "M7 4l13 8-13 8z" : "M6 4h4v16H6zM14 4h4v16h-4z"} />
        </button>
      </Show>
      <strong class="camera-clock">{time(now().position)}</strong>
      <div class="camera-seek">
        <input
          type="range"
          min={0}
          max={now().length / 1000}
          step={1}
          value={now().position / 1000}
          tabindex={props.tv ? -1 : undefined}
          aria-label={t("Place in the recording")}
          aria-valuetext={time(now().position)}
          onInput={(e) => {
            video.currentTime = e.currentTarget.valueAsNumber;
          }}
          onPointerMove={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            if (box.width > 0)
              setPointed(
                Math.min(1, Math.max(0, (e.clientX - box.left) / box.width)) * now().length,
              );
          }}
          onPointerLeave={() => setPointed(undefined)}
        />
        <Show when={now().length > 0}>
          <For each={gapsIn(props.parts)}>
            {(gap) => <span class="camera-gap" style={{ left: share(gap.position) }} />}
          </For>
        </Show>
        <Show when={pointed() !== undefined}>
          <span class="camera-pointed" style={{ left: share(pointed() ?? 0) }}>
            {time(pointed() ?? 0)}
          </span>
        </Show>
      </div>
      <span class="camera-position">
        {formatClock(now().position)} / {formatClock(now().length)}
      </span>
      <Show when={!props.tv}>
        <button
          type="button"
          aria-label={now().muted ? t("Turn the sound on") : t("Turn the sound off")}
          onClick={() => {
            video.muted = !video.muted;
            // Turned down to nothing before: otherwise it would stay silent.
            if (!video.muted && video.volume === 0) video.volume = 1;
          }}
        >
          <Icon
            path={`M3 9v6h4l5 5V4L7 9z${
              now().muted
                ? "M15 9.4 16.4 8 19 10.6 21.6 8 23 9.4 20.4 12 23 14.6 21.6 16 19 13.4 16.4 16 15 14.6 17.6 12z"
                : "M14.5 7.5v9a5 5 0 0 0 0-9z"
            }`}
          />
        </button>
        <input
          type="range"
          class="camera-volume"
          min={0}
          max={1}
          step={0.05}
          value={now().volume}
          aria-label={t("Volume")}
          aria-valuetext={`${Math.round(now().volume * 100)} %`}
          onInput={(e) => {
            video.volume = e.currentTarget.valueAsNumber;
            video.muted = video.volume === 0;
          }}
        />
        <button type="button" aria-label={t("Full screen")} onClick={() => props.onFullScreen()}>
          <Icon path="M4 4h6v2H6v4H4zM14 4h6v6h-2V6h-4zM4 14h2v4h4v2H4zM18 14h2v6h-6v-2h4z" />
        </button>
      </Show>
    </div>
  );
}
