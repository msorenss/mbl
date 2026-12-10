import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import JellyfinSettings from "./JellyfinSettings";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

it("turns the Jellyfin API on and says so", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { jellyfinApiEnabled: false },
    response: new Response(),
  } as never);
  const patch = vi.spyOn(client, "PATCH").mockResolvedValue({
    data: { jellyfinApiEnabled: true },
    response: new Response(),
  } as never);
  const root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => createComponent(JellyfinSettings, {}), root);
  await tick();
  const toggle = root.querySelector<HTMLInputElement>("input[type=checkbox]") as HTMLInputElement;
  expect(toggle.checked).toBe(false);
  toggle.click();
  root.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await tick();
  expect(patch).toHaveBeenCalledWith("/api/v1/system/settings", {
    body: { jellyfinApiEnabled: true },
  });
  expect(root.querySelector("[role=status]")?.textContent).toContain("can now sign in");
});
