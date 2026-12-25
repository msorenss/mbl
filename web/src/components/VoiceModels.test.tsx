import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import VoiceModels, { songTime } from "./VoiceModels";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const model = (id: "fast" | "best", over: Record<string, unknown> = {}) => ({
  id,
  name: id === "fast" ? "Spleeter" : "HTDemucs",
  installed: true,
  secondsPerMinute: id === "fast" ? 10 : 142,
  measured: false,
  downloadBytes: 39_000_000,
  memoryBytes: 800_000_000,
  lowMemory: false,
  ...over,
});
const component = (id: string, installed: boolean) => ({
  id,
  job: "voiceSeparation",
  name: id,
  description: "",
  sizeBytes: 1,
  installed,
  available: true,
  note: null,
});

function show(models: unknown, components: unknown[]) {
  vi.spyOn(client, "GET").mockResolvedValue({ data: models } as never);
  const onInstall = vi.fn();
  const root = document.body.appendChild(document.createElement("div"));
  dispose = render(
    () =>
      createComponent(VoiceModels, {
        components: components as never,
        busy: false,
        downloading: null,
        share: null,
        onInstall,
        onRemove: vi.fn(),
      }),
    root,
  );
  return { root, onInstall };
}
const press = (root: HTMLElement, id: string, text: string) =>
  [...root.querySelectorAll<HTMLButtonElement>(`[data-model=${id}] button`)]
    .find((b) => b.textContent === text)
    ?.click();

it("says how long a song takes in words that fit", () => {
  expect(songTime(10)).toBe("About 30 seconds for a 3-minute song");
  expect(songTime(142)).toBe("About 7 minutes for a 3-minute song");
  expect(songTime(0.1)).toBe("About 1 seconds for a 3-minute song");
});

it("shows both models, measures one and switches to it", async () => {
  const { root } = show({ inUse: "fast", models: [model("fast"), model("best")] }, [
    component("spleeter", true),
    component("htdemucs", true),
  ]);
  await tick();
  expect(root.querySelector("[data-model=fast]")?.textContent).toContain("In use");
  expect(root.querySelector("[data-model=best]")?.textContent).toContain(
    "About 7 minutes for a 3-minute song",
  );
  const measured = {
    inUse: "fast",
    models: [model("fast"), model("best", { secondsPerMinute: 42, measured: true })],
  };
  const post = vi.spyOn(client, "POST").mockResolvedValue({ data: measured } as never);
  press(root, "best", "Measure speed");
  await tick();
  expect(post.mock.calls[0][1]).toEqual({ params: { path: { model: "best" } } });
  expect(root.querySelector("[data-model=best]")?.textContent).toContain(
    "Measured on this computer",
  );
  const put = vi
    .spyOn(client, "PUT")
    .mockResolvedValue({ data: { ...measured, inUse: "best" } } as never);
  press(root, "best", "Use");
  await tick();
  expect(put.mock.calls[0][1]).toEqual({ body: { model: "best" } });
  expect(root.querySelector("[data-model=best]")?.textContent).toContain("In use");
});

it("installs a missing model and warns about little memory", async () => {
  const { root, onInstall } = show(
    { inUse: null, models: [model("best", { installed: false, lowMemory: true })] },
    [component("htdemucs", false)],
  );
  await tick();
  expect(root.textContent).toContain("This computer has little memory for this model.");
  press(root, "best", "Install");
  expect(onInstall.mock.calls[0][0].id).toBe("htdemucs");
});
