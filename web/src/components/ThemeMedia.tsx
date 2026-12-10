import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";

type Extra = components["schemas"]["ExtraLink"];

const SONG_KEY = "mbl.title.themeSongs";
const VIDEO_KEY = "mbl.title.backdropVideos";
/** Theme songs play quietly and fade in over this long. */
const SONG_VOLUME = 0.35;
const FADE_MS = 2500;

export function themeChoice(key: string): boolean {
  try {
    return localStorage.getItem(key) === "on";
  } catch {
    return false;
  }
}

function saveChoice(key: string, on: boolean) {
  try {
    localStorage.setItem(key, on ? "on" : "off");
  } catch {
    // Private mode: the choice lasts for this page only.
  }
}

export const themeSongs = (extras: Extra[]) => extras.filter((e) => e.kind === "theme");
export const backdropVideos = (extras: Extra[]) => extras.filter((e) => e.kind === "backdrop");

const directUrl = (extra: Extra) => `/api/v1/stream/direct/${extra.partId}`;

/**
 * A title's theme song (played once, quietly, fading in) and backdrop video (muted, looping,
 * behind the title). Both are off until the viewer turns them on with the buttons; the choice
 * is kept on this device. Nothing plays while MBL's player is open.
 */
export default function ThemeMedia(props: {
  extras: Extra[];
  /** Where the backdrop video goes; the component draws it there when on. */
  onBackdrop: (url: string | null) => void;
}) {
  const { activeItem } = usePlayer();
  const [songOn, setSongOn] = createSignal(themeChoice(SONG_KEY));
  const [videoOn, setVideoOn] = createSignal(themeChoice(VIDEO_KEY));
  const song = () => themeSongs(props.extras)[0];
  const video = () => backdropVideos(props.extras)[0];
  let audio: HTMLAudioElement | undefined;
  let fade: number | undefined;

  const stopSong = () => {
    if (fade !== undefined) window.clearInterval(fade);
    fade = undefined;
    if (audio) {
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
    }
    audio = undefined;
  };

  createEffect(() => {
    const s = song();
    const playing = activeItem() !== null;
    stopSong();
    if (!s || !songOn() || playing) return;
    const a = new Audio(directUrl(s));
    a.volume = 0;
    audio = a;
    a.play()
      .then(() => {
        const started = Date.now();
        fade = window.setInterval(() => {
          const share = Math.min(1, (Date.now() - started) / FADE_MS);
          a.volume = SONG_VOLUME * share;
          if (share >= 1 && fade !== undefined) {
            window.clearInterval(fade);
            fade = undefined;
          }
        }, 100);
      })
      // The browser may refuse sound before the viewer has touched the page.
      .catch(() => undefined);
  });

  createEffect(() => {
    const v = video();
    props.onBackdrop(v && videoOn() && activeItem() === null ? directUrl(v) : null);
  });

  onCleanup(() => {
    stopSong();
    props.onBackdrop(null);
  });

  const toggle = (key: string, value: boolean, set: (v: boolean) => void) => {
    saveChoice(key, value);
    set(value);
  };

  return (
    <Show when={song() || video()}>
      <div class="mbl-theme-media" style={{ display: "flex", gap: "6px", "flex-wrap": "wrap" }}>
        <Show when={song()}>
          <button
            type="button"
            class="mbl-chip"
            aria-pressed={songOn()}
            onClick={() => toggle(SONG_KEY, !songOn(), setSongOn)}
          >
            {songOn() ? "Theme song on" : "Play theme song"}
          </button>
        </Show>
        <Show when={video()}>
          <button
            type="button"
            class="mbl-chip"
            aria-pressed={videoOn()}
            onClick={() => toggle(VIDEO_KEY, !videoOn(), setVideoOn)}
          >
            {videoOn() ? "Backdrop video on" : "Play backdrop video"}
          </button>
        </Show>
      </div>
    </Show>
  );
}
