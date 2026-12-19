import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import LyricsSettings from "./LyricsSettings";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const settings = (over: Record<string, unknown> = {}) => ({
  data: {
    enabled: false,
    karalyrUrl: "https://karalyr.com",
    lrclibUrl: "https://lrclib.net",
    cachedTracks: 3,
    cacheMisses: 1,
    ...over,
  },
  response: new Response(),
});

const mount = async () => {
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => createComponent(LyricsSettings, {}), root);
  await tick();
  return root;
};

it("turns online lyrics on with the providers' addresses", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(settings() as never);
  const put = vi
    .spyOn(client, "PUT")
    .mockResolvedValue(settings({ enabled: true, lrclibUrl: "" }) as never);
  const root = await mount();
  expect(root.textContent).toContain("Saved: 3 tracks with lyrics, 1 without.");
  const toggle = root.querySelector<HTMLInputElement>("input[type=checkbox]") as HTMLInputElement;
  toggle.click();
  const lrclib = root.querySelectorAll<HTMLInputElement>("input[type=url]")[1] as HTMLInputElement;
  lrclib.value = "";
  lrclib.dispatchEvent(new Event("input", { bubbles: true }));
  root.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/system/lyrics", {
    body: { enabled: true, karalyrUrl: "https://karalyr.com", lrclibUrl: "" },
  });
  expect(root.querySelector("[role=status]")?.textContent).toBe("Saved.");
});

it("shows the server's reason when an address is refused, and clears the saved lyrics", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(settings() as never);
  vi.spyOn(client, "PUT").mockResolvedValue({
    error: { error: { code: "validation", message: "Karalyr URL must use http:// or https://" } },
    response: new Response(null, { status: 422 }),
  } as never);
  const del = vi
    .spyOn(client, "DELETE")
    .mockResolvedValue(settings({ cachedTracks: 0, cacheMisses: 0 }) as never);
  const root = await mount();
  root.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await tick();
  expect(root.querySelector("[role=alert]")?.textContent).toContain("http:// or https://");
  const clear = [...root.querySelectorAll("button")].find((b) =>
    b.textContent?.includes("Clear saved lyrics"),
  ) as HTMLButtonElement;
  clear.click();
  await tick();
  expect(del).toHaveBeenCalledWith("/api/v1/system/lyrics/cache");
  expect(root.textContent).toContain("Saved: 0 tracks with lyrics, 0 without.");
  expect(clear.disabled).toBe(true);
});
