import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import type { KaraokeMember } from "../../utils/karaokeRoom";
import { VoiceLevels } from "./KaraokeHost";

afterEach(() => {
  document.body.innerHTML = "";
});

const member = (id: string, name: string, score = 0) =>
  ({ id, name, score, colour: 0, singing: true, isHost: false }) as KaraokeMember;

it("has a volume per singer on the TV, and keeps the slider when scores arrive", () => {
  const [members, setMembers] = createSignal([member("a", "Ann"), member("b", "Bo")]);
  const [levels, setLevels] = createSignal<Record<string, number>>({});
  const onLevel = vi.fn((id: string, level: number) =>
    setLevels((all) => ({ ...all, [id]: level })),
  );
  const host = document.body.appendChild(document.createElement("div"));
  const dispose = render(
    () => <VoiceLevels members={members()} voices={["b"]} levels={levels()} onLevel={onLevel} />,
    host,
  );
  const sliders = () => [...host.querySelectorAll("input")];
  expect(sliders()).toHaveLength(1);
  const slider = sliders()[0];
  expect(slider.getAttribute("aria-label")).toBe("Volume for Bo");
  expect(slider.value).toBe("1");
  slider.value = "0.5";
  slider.dispatchEvent(new InputEvent("input", { bubbles: true }));
  expect(onLevel).toHaveBeenCalledWith("b", 0.5);

  // Every score brings new member objects; the slider in the hand is the same element.
  setMembers([member("a", "Ann", 10), member("b", "Bo", 500)]);
  expect(sliders()[0]).toBe(slider);
  expect(slider.value).toBe("0.5");
  dispose();
});
