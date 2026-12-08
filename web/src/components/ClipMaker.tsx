import { createSignal, Show } from "solid-js";
import { clipLink, clock, MAX_CLIP_MS } from "../utils/clips";

/** Makes a link to a stretch of the title: the last 30 seconds by default. */
export default function ClipMaker(props: {
  itemId: number;
  positionMs: number;
  durationMs: number;
  onClose: () => void;
}) {
  const [startS, setStartS] = createSignal(Math.max(0, Math.floor(props.positionMs / 1000) - 30));
  const [endS, setEndS] = createSignal(Math.max(1, Math.ceil(props.positionMs / 1000)));
  const [notice, setNotice] = createSignal("");
  const valid = () => endS() > startS() && (endS() - startS()) * 1000 <= MAX_CLIP_MS;
  const link = () =>
    clipLink(window.location.origin, props.itemId, {
      startMs: startS() * 1000,
      endMs: endS() * 1000,
    });
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(link());
      setNotice("Link copied.");
    } catch {
      setNotice("Copy the link from the field.");
    }
  };
  const max = Math.max(1, Math.ceil(props.durationMs / 1000));
  return (
    <div class="mbl-player-popover" role="dialog" aria-label="Make a clip">
      <strong>Make a clip</strong>
      <label>
        Start (seconds)
        <input
          type="number"
          min="0"
          max={max}
          value={startS()}
          onInput={(e) => setStartS(Math.max(0, Number(e.currentTarget.value) || 0))}
        />
      </label>
      <label>
        End (seconds)
        <input
          type="number"
          min="1"
          max={max}
          value={endS()}
          onInput={(e) => setEndS(Math.min(max, Number(e.currentTarget.value) || 0))}
        />
      </label>
      <p>
        <small>{`${clock(startS() * 1000)} – ${clock(endS() * 1000)}`}</small>
      </p>
      <Show
        when={valid()}
        fallback={
          <p role="alert">
            <small>A clip ends after it starts and is at most 10 minutes long.</small>
          </p>
        }
      >
        <input
          type="text"
          readOnly
          value={link()}
          aria-label="Clip link"
          onFocus={(e) => e.currentTarget.select()}
        />
        <div style={{ display: "flex", gap: "8px" }}>
          <button type="button" onClick={() => void copy()}>
            Copy link
          </button>
          <button type="button" onClick={props.onClose}>
            Close
          </button>
        </div>
        <p>
          <small>
            The link only plays for people signed in to this server who may see the title.
          </small>
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status">
          <small>{notice()}</small>
        </p>
      </Show>
    </div>
  );
}
