import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it } from "vitest";
import { VIDEO_KEY } from "../../utils/visualizer";
import { useVideoVisualizer } from "./VideoVisualizer";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  localStorage.clear();
});

function mount(allowed: boolean) {
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <Harness allowed={allowed} />, root);
  return root;
}

function Harness(props: { allowed: boolean }) {
  const [allowed] = createSignal(props.allowed);
  let media: HTMLVideoElement | undefined;
  const visual = useVideoVisualizer(() => media, allowed);
  return (
    <div>
      <video ref={media}>
        <track kind="captions" />
      </video>
      <visual.Overlay />
      <visual.Picker id="v" />
    </div>
  );
}

describe("useVideoVisualizer", () => {
  it("offers the styles for MBL's own stream and remembers the choice", () => {
    const root = mount(true);
    const select = root.querySelector("select#v") as HTMLSelectElement;
    expect([...select.options].map((o) => o.value)).toEqual(["off", "rings", "bars", "wave"]);
    select.value = "bars";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(localStorage.getItem(VIDEO_KEY)).toBe("bars");
    expect(localStorage.getItem("mbl.visualizer")).toBeNull();
  });

  it("offers nothing for a stream from another site", () => {
    const root = mount(false);
    expect(root.querySelector("select")).toBeNull();
  });
});
