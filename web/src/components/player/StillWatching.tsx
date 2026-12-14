import type { StillWatchingReason } from "./useSleepGuard";

/** Asked when the sleep timer paused playback or several titles started on their own. */
export function StillWatching(props: {
  reason: StillWatchingReason;
  onKeepWatching: () => void;
  onStop: () => void;
}) {
  return (
    <div class="mbl-player-still" role="alertdialog" aria-label="Are you still watching?">
      <p>
        <strong>Are you still watching?</strong>
      </p>
      <p>
        <small>
          {props.reason === "timer"
            ? "The sleep timer paused playback."
            : "Several titles have started on their own."}
        </small>
      </p>
      <div style={{ display: "flex", gap: "8px", "justify-content": "center" }}>
        <button type="button" onClick={props.onKeepWatching}>
          Keep watching
        </button>
        <button type="button" onClick={props.onStop}>
          Stop
        </button>
      </div>
    </div>
  );
}
