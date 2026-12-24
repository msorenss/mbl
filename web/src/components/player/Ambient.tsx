import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import {
  AMBIENT_LABELS,
  AMBIENT_MODES,
  type AmbientMode,
  ambientMode,
  glowStrength,
  loudness,
  STEADY,
  setAmbientMode,
} from "../../utils/ambient";
import { audioGraph, wakeAudioGraph } from "../../utils/audioGraph";

/** The copy of the picture: so small that drawing it costs next to nothing. */
const WIDTH = 32;
const HEIGHT = 18;
/** Ten times a second is enough for something this blurred. */
const EVERY_MS = 100;

const calm = () =>
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * Ambient light for a video player: `Backdrop` goes right before the `<video>` in a positioned
 * box, and shows wherever the picture does not reach. `sound` says whether Web Audio may read
 * the element (MBL's own streams, `canVisualize`); the sound goes through it only when the
 * viewer chose that the glow follows it.
 */
export function useAmbient(
  media: () => HTMLVideoElement | undefined,
  allowed: () => boolean,
  sound: () => boolean,
) {
  const [choice, setChoice] = createSignal<AmbientMode>(ambientMode());
  const modes = () => AMBIENT_MODES.filter((m) => m !== "sound" || (sound() && !calm()));
  /** The choice as far as it can be followed here. */
  const mode = (): AmbientMode =>
    !allowed() ? "off" : modes().includes(choice()) ? choice() : "glow";
  const on = () => mode() !== "off";
  let analyser: AnalyserNode | null = null;

  /** From `play` or a click, as browsers want for sound. */
  const attach = () => {
    const el = media();
    if (!el || mode() !== "sound") return;
    const graph = audioGraph(el);
    wakeAudioGraph(graph);
    analyser = graph?.analyser ?? null;
  };
  const choose = (next: AmbientMode) => {
    setAmbientMode(next);
    setChoice(next);
    attach();
  };

  const Backdrop = () => {
    let canvas!: HTMLCanvasElement;
    let strength = STEADY;
    let bins: Uint8Array<ArrayBuffer> | undefined;
    let fresh = true;
    const draw = () => {
      const video = media();
      const ctx = canvas.getContext("2d");
      if (!video || !ctx || document.hidden) return;
      if (video.readyState < 2) return;
      // While paused only a new picture (a seek) is drawn: the glow stands still with it.
      ctx.globalAlpha = fresh ? 1 : calm() ? 0.08 : 0.25;
      try {
        ctx.drawImage(video, 0, 0, WIDTH, HEIGHT);
        fresh = false;
      } catch {
        // A browser that does not hand out the picture: no glow.
      }
      if (mode() === "sound" && analyser && !video.paused) {
        if (bins?.length !== analyser.frequencyBinCount)
          bins = new Uint8Array(analyser.frequencyBinCount);
        analyser.getByteFrequencyData(bins);
        strength = glowStrength(strength, loudness(bins));
      } else strength = STEADY;
      canvas.style.opacity = strength.toFixed(3);
    };
    const timer = setInterval(draw, EVERY_MS);
    onCleanup(() => clearInterval(timer));
    return (
      <div class="mbl-ambient" aria-hidden="true">
        <canvas ref={canvas} width={WIDTH} height={HEIGHT} data-testid="ambient" />
      </div>
    );
  };

  /** For the players with a settings row: a label and its menu. */
  const Picker = (props: { id: string }) => (
    <Show when={allowed()}>
      <label for={props.id}>Ambient light</label>
      <select
        id={props.id}
        value={mode()}
        onChange={(event) => choose(event.currentTarget.value as AmbientMode)}
      >
        <For each={modes()}>{(m) => <option value={m}>{AMBIENT_LABELS[m]}</option>}</For>
      </select>
    </Show>
  );

  createEffect(() => {
    // The black behind the picture would hide the glow.
    media()?.classList.toggle("mbl-ambient-video", on());
  });

  return {
    allowed,
    attach,
    choose,
    mode,
    modes,
    on,
    Backdrop: () => (
      <Show when={on()}>
        <Backdrop />
      </Show>
    ),
    Picker,
  };
}
