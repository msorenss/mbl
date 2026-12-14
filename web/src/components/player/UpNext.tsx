import { Show } from "solid-js";
import type { Episode } from "../../api/nextEpisode";
import { frameUrl } from "../../utils/frameUrl";
import { Button } from "../ui";

/** The next episode near the end of this one, with autoplay. */
export function UpNext(props: {
  episode: Episode | null;
  error: string;
  onRetry: () => void;
  onPlay: () => void;
  /** Starting is not possible right now (starting, connecting, changing quality …). */
  playDisabled: boolean;
  autoplay: boolean;
  autoplayDisabled: boolean;
  onAutoplay: (on: boolean) => void;
}) {
  return (
    <aside
      aria-label="Up next"
      style={{
        position: "absolute",
        right: "24px",
        bottom: "160px",
        padding: "16px",
        background: "#17191f",
        color: "white",
        "z-index": 10006,
        "max-width": "min(360px, 90vw)",
      }}
    >
      <Show when={props.error}>
        <p role="alert">{props.error}</p>
        <Button onClick={props.onRetry}>Retry next episode</Button>
      </Show>
      <Show when={props.episode}>
        {(episode) => (
          <>
            <h2>Up next</h2>
            <Show
              when={
                episode().posterId
                  ? `/api/v1/images/${episode().posterId}?w=480`
                  : frameUrl({ ...episode(), kind: episode().kind ?? "episode" }, false)
              }
            >
              {(src) => (
                <img
                  src={src()}
                  alt=""
                  style={{
                    width: "100%",
                    "aspect-ratio": "16 / 9",
                    "object-fit": "cover",
                    "border-radius": "var(--radius-sm)",
                    background: "#000",
                  }}
                  onError={(e) => {
                    e.currentTarget.style.display = "none";
                  }}
                />
              )}
            </Show>
            <p>{episode().title}</p>
            <Button disabled={props.playDisabled} onClick={props.onPlay}>
              Play next episode
            </Button>
            <label style={{ display: "block" }}>
              <input
                type="checkbox"
                disabled={props.autoplayDisabled}
                checked={props.autoplay}
                onChange={(event) => props.onAutoplay(event.currentTarget.checked)}
              />
              Automatically play next episode
            </label>
          </>
        )}
      </Show>
    </aside>
  );
}
