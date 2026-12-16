import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { expect, it } from "vitest";
import type { VisualizerStyle } from "../../utils/visualizer";
import { MusicVisualizer, withAlpha } from "./MusicVisualizer";

it("turns hex and named colours into see-through ones", () => {
  expect(withAlpha("#f5a524", 0.5)).toBe("rgba(245, 165, 36, 0.5)");
  expect(withAlpha("#fff", 2)).toBe("rgba(255, 255, 255, 1)");
  expect(withAlpha("teal", 0.25)).toBe("color-mix(in srgb, teal 25%, transparent)");
});

it("stays out of the way: hidden from screen readers and clicks", () => {
  const [style] = createSignal<VisualizerStyle>("rings");
  const host = document.createElement("div");
  const dispose = render(() => <MusicVisualizer style={style} analyser={() => null} />, host);
  const wrap = host.querySelector("[data-testid=music-visualizer]")?.parentElement as HTMLElement;
  expect(wrap.getAttribute("aria-hidden")).toBe("true");
  expect(wrap.style.pointerEvents).toBe("none");
  dispose();
});
