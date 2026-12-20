import { createSignal, For, onCleanup, Show } from "solid-js";
import {
  audioGraph,
  closeAudioGraph,
  existingAudioGraph,
  wakeAudioGraph,
} from "../../utils/audioGraph";
import {
  setVisualizerStyle,
  VIDEO_KEY,
  VISUALIZER_LABELS,
  VISUALIZER_STYLES,
  type VisualizerStyle,
  visualizerStyle,
} from "../../utils/visualizer";
import { MusicVisualizer } from "./MusicVisualizer";

/**
 * The music visualiser for a video player with the browser's own controls (WebTV, Live TV):
 * a picture over the dimmed video, and a menu to choose it. Offered only for MBL's own
 * streams (`canVisualize`); the element's sound then goes through Web Audio until it closes.
 */
export function useVideoVisualizer(
  media: () => HTMLMediaElement | undefined,
  allowed: () => boolean,
) {
  const [style, setStyle] = createSignal<VisualizerStyle>(visualizerStyle(VIDEO_KEY));
  const [analyser, setAnalyser] = createSignal<AnalyserNode | null>(null);
  const attach = () => {
    const el = media();
    if (!el || style() === "off" || !allowed()) return;
    const graph = audioGraph(el);
    wakeAudioGraph(graph);
    setAnalyser(graph?.analyser ?? null);
  };
  const choose = (next: VisualizerStyle) => {
    setVisualizerStyle(next, VIDEO_KEY);
    setStyle(next);
    attach();
  };
  onCleanup(() => {
    const el = media();
    if (existingAudioGraph(el)) closeAudioGraph(el);
  });
  const on = () => style() !== "off" && allowed() && analyser() !== null;

  /** Over the video: dims it and draws the picture. */
  const Overlay = () => (
    <Show when={on()}>
      <div
        aria-hidden="true"
        style={{
          position: "absolute",
          // Stops above the browser's own controls, which stay readable and clickable.
          inset: "0 0 48px 0",
          "pointer-events": "none",
          background: "rgba(0, 0, 0, 0.55)",
        }}
      >
        <MusicVisualizer style={style} analyser={analyser} />
      </div>
    </Show>
  );

  /** The menu under the video. */
  const Picker = (props: { id: string }) => (
    <Show when={allowed()}>
      <label for={props.id} style={{ display: "inline-flex", gap: "8px", "align-items": "center" }}>
        <span>Visualiser</span>
        <select
          id={props.id}
          value={style()}
          onChange={(event) => choose(event.currentTarget.value as VisualizerStyle)}
        >
          <For each={VISUALIZER_STYLES}>
            {(s) => <option value={s}>{VISUALIZER_LABELS[s]}</option>}
          </For>
        </select>
      </label>
    </Show>
  );

  return { attach, Overlay, Picker };
}
