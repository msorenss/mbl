import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import { RecordingSettings } from "./RecordingSettings";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const GB = 1024 ** 3;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const status = (settings: Record<string, unknown> = {}) => ({
  data: {
    settings: { archiveLimitGb: null, whenFull: "removeOldest", findAds: true, ...settings },
    archiveBytes: 42 * GB,
    availableBytes: 7.5 * GB,
  },
  response: new Response(),
});

const mount = async () => {
  vi.spyOn(client, "GET").mockResolvedValue(status() as never);
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => createComponent(RecordingSettings, {}), root);
  await tick();
  return root;
};
const setLimit = (root: HTMLElement, value: string) => {
  const limit = root.querySelector("input[type=number]") as HTMLInputElement;
  limit.value = value;
  limit.dispatchEvent(new Event("input", { bubbles: true }));
};
const submit = async (root: HTMLElement) => {
  root.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await tick();
};

it("saves without a limit, and with ad search off", async () => {
  const root = await mount();
  const put = vi.spyOn(client, "PUT").mockResolvedValue(status({ findAds: false }) as never);
  expect(root.textContent).toContain("Recordings use 42 GB. 7.5 GB is free on the disk.");
  expect(root.querySelector("select")).toBeNull();
  (root.querySelector("input[type=checkbox]") as HTMLInputElement).click();
  await submit(root);
  expect(put).toHaveBeenCalledWith("/api/v1/livetv/recordings/settings", {
    body: { archiveLimitGb: null, whenFull: "removeOldest", findAds: false },
  });
  expect(root.querySelector("[role=status]")?.textContent).toBe("Saved.");
});

it("asks before a limit that removes recordings right away", async () => {
  const root = await mount();
  const put = vi.spyOn(client, "PUT").mockResolvedValue(status({ archiveLimitGb: 20 }) as never);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  setLimit(root, "20");
  await submit(root);
  expect(confirm).toHaveBeenCalledOnce();
  expect(put).not.toHaveBeenCalled();

  const whenFull = root.querySelector("select") as HTMLSelectElement;
  whenFull.value = "stopRecording";
  whenFull.dispatchEvent(new Event("change", { bubbles: true }));
  await submit(root);
  expect(confirm).toHaveBeenCalledOnce();
  expect(put).toHaveBeenCalledWith("/api/v1/livetv/recordings/settings", {
    body: { archiveLimitGb: 20, whenFull: "stopRecording", findAds: true },
  });
});
