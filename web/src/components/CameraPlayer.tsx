import Hls from "hls.js";
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { Portal } from "solid-js/web";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { isBack } from "../tv/spatialNav";
import { hlsLoadPolicy } from "../utils/hlsRecovery";
import type { RecordedPart } from "../utils/recordingClock";
import { CameraStill } from "./CameraStill";
import { CameraTimeline } from "./CameraTimeline";
import { Button } from "./ui";

type Viewing = components["schemas"]["CameraViewing"];

/** What to show: a camera now, something it saw, or a part of what it recorded. */
export type CameraVideo = {
  title: string;
  open: () => Promise<{ data?: Viewing; error?: unknown }>;
  /** A live picture falls back to this camera's stills. */
  camera?: string;
  /** The camera has no live stream: stills from the start. */
  stills?: boolean;
};

type Props = { video: CameraVideo; tv?: boolean; onClose: () => void };

/** Plays a camera over the page. A remote works it in TV mode; Escape closes it everywhere. */
export function CameraPlayer(props: Props) {
  // Outside the page, whose own bars would otherwise lie on top of it.
  return (
    <Portal>
      <Player {...props} />
    </Portal>
  );
}

function Player(props: Props) {
  const { t } = useI18n();
  let element: HTMLVideoElement | undefined;
  let dialog: HTMLDivElement | undefined;
  let closeButton: HTMLButtonElement | undefined;
  let hls: Hls | undefined;
  let viewing: string | undefined;
  let closed = false;
  let retried = false;
  const [state, setState] = createSignal<"opening" | "playing" | "stills" | "failed">("opening");
  const [message, setMessage] = createSignal("");
  // Known for most recordings. Without them the browser's own controls show the position only.
  const [parts, setParts] = createSignal<RecordedPart[]>([]);

  const release = () => {
    hls?.destroy();
    hls = undefined;
    element?.pause();
    element?.removeAttribute("src");
    const id = viewing;
    viewing = undefined;
    if (id)
      void client
        .DELETE("/api/v1/cameras/viewings/{viewing}", { params: { path: { viewing: id } } })
        .catch(() => undefined);
  };
  const fail = (text: string) => {
    if (closed) return;
    release();
    setMessage(text);
    setState(props.video.camera ? "stills" : "failed");
  };
  // The camera or its network hiccuped, or the computer slept: once more before giving up.
  const lost = () => {
    if (closed) return;
    if (retried || !props.video.camera) return fail(t("This video could not be played here."));
    retried = true;
    release();
    void open();
  };
  const open = async () => {
    setState("opening");
    const answer = await props.video.open().catch(() => undefined);
    if (!answer?.data) {
      fail(
        apiErrorMessage(answer?.error, t("The camera does not answer.")).replace(
          /^(external service|unavailable|conflict|validation): /,
          "",
        ),
      );
      return;
    }
    viewing = answer.data.viewingId;
    if (closed || !element) return release();
    setParts(answer.data.parts ?? []);
    const url = new URL(answer.data.streamUrl, window.location.href).href;
    const play = () => void element?.play().catch(() => undefined);
    if (Hls.isSupported()) {
      const instance = new Hls({
        manifestLoadPolicy: hlsLoadPolicy(),
        playlistLoadPolicy: hlsLoadPolicy(),
        fragLoadPolicy: hlsLoadPolicy(),
        liveSyncDurationCount: 2,
        liveMaxLatencyDurationCount: 6,
      });
      hls = instance;
      instance.on(Hls.Events.MANIFEST_PARSED, play);
      instance.on(Hls.Events.ERROR, (_event, data) => {
        if (!data.fatal || hls !== instance) return;
        // A picture this browser cannot show will not get better by asking again.
        if (data.type === Hls.ErrorTypes.NETWORK_ERROR) lost();
        else fail(t("This browser cannot show the camera's video format."));
      });
      instance.loadSource(url);
      instance.attachMedia(element);
    } else {
      element.src = url;
      play();
    }
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const handled = () => {
      e.preventDefault();
      e.stopImmediatePropagation();
    };
    if (props.tv ? isBack(e) : e.key === "Escape") {
      handled();
      props.onClose();
      return;
    }
    if (!props.tv) return;
    // Nothing under the picture may move meanwhile.
    handled();
    if (!element || state() !== "playing") return;
    if (["Enter", " ", "MediaPlayPause", "MediaPlay", "MediaPause"].includes(e.key)) {
      if (element.paused) void element.play().catch(() => undefined);
      else element.pause();
    } else if (!props.video.camera) {
      const step = { ArrowLeft: -10, MediaRewind: -10, ArrowRight: 10, MediaFastForward: 10 }[
        e.key
      ];
      if (step) element.currentTime = Math.max(0, element.currentTime + step);
    }
  };
  const fullScreen = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => undefined);
    // The whole player, so that the clock comes along; an iPhone can only take the video.
    else if (dialog?.requestFullscreen) void dialog.requestFullscreen().catch(() => undefined);
    else (element as { webkitEnterFullscreen?: () => void } | undefined)?.webkitEnterFullscreen?.();
  };
  onMount(() => {
    window.addEventListener("keydown", onKeyDown, true);
    if (!props.tv) closeButton?.focus();
    if (props.video.stills) setState("stills");
    else void open();
  });
  onCleanup(() => {
    closed = true;
    window.removeEventListener("keydown", onKeyDown, true);
    release();
  });

  return (
    <div
      ref={dialog}
      class="camera-player"
      role="dialog"
      aria-modal="true"
      aria-label={props.video.title}
    >
      <div class="camera-player-bar">
        <strong>{props.video.title}</strong>
        <Show when={!props.tv}>
          <Button ref={closeButton} variant="secondary" onClick={() => props.onClose()}>
            {t("Close")}
          </Button>
        </Show>
      </div>
      <Show when={state() === "opening"}>
        <p class="camera-player-note" role="status">
          {t("Opening the camera…")}
        </p>
      </Show>
      <Show when={message()}>
        <p class="camera-player-note" role="alert">
          {message()}
          <Show when={state() === "stills"}>
            <br />
            {t("Showing still pictures instead.")}
          </Show>
        </p>
      </Show>
      <Show when={state() === "stills" && props.video.camera}>
        {(camera) => <CameraStill id={camera()} height={1080} every={1000} class="camera-video" />}
      </Show>
      <video
        ref={element}
        class="camera-video"
        style={{ display: state() === "stills" || state() === "failed" ? "none" : undefined }}
        controls={!props.tv && parts().length === 0}
        muted={!!props.video.camera}
        playsinline
        onPlaying={() => {
          retried = false;
          setState("playing");
        }}
      />
      <Show when={parts().length > 0 && state() !== "failed" && element}>
        {(video) => (
          <CameraTimeline video={video()} parts={parts()} tv={props.tv} onFullScreen={fullScreen} />
        )}
      </Show>
    </div>
  );
}
