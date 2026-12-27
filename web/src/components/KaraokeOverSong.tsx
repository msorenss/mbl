import { createResource, createSignal, onCleanup, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import { useI18n } from "../i18n";
import { type KaraokeRecording, recordingUrl } from "../utils/karaokeRecordings";

const POLL_MS = 1000;
/** The song is moved to the voice when they are further apart than this. */
const DRIFT_S = 0.12;
/** The song a little lower than the voice. */
const SONG_VOLUME = 0.7;

class Refused extends Error {}

/** Where the song a recording was sung to is played from, in the key it was sung in. */
async function songUrl(recording: KaraokeRecording, stopped: () => boolean): Promise<string> {
  const { itemId, songKey, key } = recording;
  const song = songKey ? `online/songs/${encodeURIComponent(songKey)}` : `items/${itemId}`;
  if (key !== 0) {
    // Only a video's backing can be moved; its own sound comes from the site.
    const track = songKey ? ("backing" as const) : ("song" as const);
    const query = { semitones: key, track };
    while (!stopped()) {
      const res = songKey
        ? await client.POST("/api/v1/online/songs/{key}/karaoke/key", {
            params: { path: { key: songKey }, query },
          })
        : await client.POST("/api/v1/items/{id}/karaoke/key", {
            params: { path: { id: itemId }, query },
          });
      if (res.data?.state === "ready")
        return `/api/v1/${song}/karaoke/key/audio?semitones=${key}&track=${track}`;
      if (res.data?.state !== "making") throw new Refused(apiErrorMessage(res.error, ""));
      await new Promise((resolve) => setTimeout(resolve, POLL_MS));
    }
    throw new Refused("");
  }
  if (songKey) return `/api/v1/${song}/karaoke/backing`;
  const res = await client.GET("/api/v1/items/{id}", { params: { path: { id: itemId } } });
  const part = res.data?.versions[0]?.parts[0]?.id;
  if (part === undefined) throw new Refused(apiErrorMessage(res.error, ""));
  return `/api/v1/stream/direct/${part}`;
}

/** Plays a recording that holds only the voice over the song, in the key it was sung in. */
export default function KaraokeOverSong(props: { recording: KaraokeRecording }) {
  const { t } = useI18n();
  let voice!: HTMLAudioElement;
  let music: HTMLAudioElement | undefined;
  let gone = false;
  const [silent, setSilent] = createSignal(false);
  const [url] = createResource(
    () => props.recording,
    (recording) => songUrl(recording, () => gone),
  );
  const start = () => props.recording.startMs / 1000;

  /** The song where the voice is, playing or not as the voice does. */
  const follow = () => {
    if (!music || silent()) return;
    const at = start() + voice.currentTime;
    if (Math.abs(music.currentTime - at) > DRIFT_S) music.currentTime = at;
    if (voice.paused || voice.ended) music.pause();
    else if (music.paused) void music.play().catch(() => undefined);
  };
  onCleanup(() => {
    gone = true;
    music?.pause();
  });

  return (
    <div>
      <Show when={url.loading}>
        <p role="status">{t("Getting the song ready…")}</p>
      </Show>
      <Show when={url.error || silent()}>
        <p role="status">
          {t("The song cannot be played with it here, so you hear only the voice.")}
        </p>
      </Show>
      <Show when={!url.loading}>
        <Show when={!url.error && url()}>
          {(src) => (
            // biome-ignore lint/a11y/useMediaCaption: the song under a singer's own recording has no captions
            <audio
              data-song=""
              ref={(element) => {
                music = element;
                element.volume = SONG_VOLUME;
              }}
              src={src()}
              preload="auto"
              onLoadedMetadata={follow}
              onError={() => setSilent(true)}
            />
          )}
        </Show>
        {/* biome-ignore lint/a11y/useMediaCaption: a singer's own recording has no captions */}
        <audio
          ref={voice}
          controls
          autoplay
          src={recordingUrl(props.recording)}
          onPlay={follow}
          onPlaying={follow}
          onPause={follow}
          onSeeked={follow}
          onTimeUpdate={follow}
          onEnded={follow}
          onWaiting={() => music?.pause()}
        />
      </Show>
    </div>
  );
}
