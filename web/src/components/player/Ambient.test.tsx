import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useAmbient } from "./Ambient";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  localStorage.clear();
  vi.unstubAllGlobals();
});

function Harness(props: { sound: boolean }) {
  const [allowed, setAllowed] = createSignal(true);
  let media: HTMLVideoElement | undefined;
  const ambient = useAmbient(
    () => media,
    allowed,
    () => props.sound,
  );
  return (
    <div>
      <ambient.Backdrop />
      <video ref={media}>
        <track kind="captions" />
      </video>
      <ambient.Picker id="a" />
      <button type="button" onClick={() => setAllowed(false)}>
        cast
      </button>
    </div>
  );
}

function mount(sound: boolean) {
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <Harness sound={sound} />, root);
  const select = () => root.querySelector<HTMLSelectElement>("select#a");
  return { root, select, glow: () => root.querySelector("[data-testid=ambient]") };
}

function choose(select: HTMLSelectElement | null, value: string) {
  if (!select) throw new Error("no menu");
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

const options = (select: HTMLSelectElement | null) =>
  [...(select?.options ?? [])].map((o) => o.value);

describe("useAmbient", () => {
  it("draws nothing until it is chosen, and goes away where it does not apply", () => {
    const { root, select, glow } = mount(true);
    expect(glow()).toBeNull();
    choose(select(), "glow");
    expect(glow()).not.toBeNull();
    expect(root.querySelector("video")?.classList.contains("mbl-ambient-video")).toBe(true);
    root.querySelector("button")?.click();
    expect(glow()).toBeNull();
    expect(root.querySelector("video")?.classList.contains("mbl-ambient-video")).toBe(false);
    expect(select()).toBeNull();
  });

  it("does not follow the sound of a stream from another site", () => {
    localStorage.setItem("mbl.ambient", "sound");
    const { select } = mount(false);
    expect(options(select())).toEqual(["off", "glow"]);
    expect(select()?.value).toBe("glow");
    // The choice itself is kept for the players that can.
    expect(localStorage.getItem("mbl.ambient")).toBe("sound");
  });

  it("does not follow the sound with reduced motion", () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true }));
    const { select } = mount(true);
    expect(options(select())).toEqual(["off", "glow"]);
  });
});
