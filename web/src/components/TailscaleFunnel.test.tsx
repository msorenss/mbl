import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import TailscaleFunnel from "./TailscaleFunnel";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const off = {
  tailscaleRunning: true,
  httpsAllowed: true,
  funnelAllowed: true,
  enabled: false,
  url: null,
  problem: null,
};
const button = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);

it("turns Funnel on after a warning and shows the internet address", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({ data: off, response: new Response() } as never);
  const put = vi.spyOn(client, "PUT").mockResolvedValue({
    data: { ...off, enabled: true, url: "https://pi.tail1.ts.net" },
    response: new Response(),
  } as never);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  dispose = render(() => createComponent(TailscaleFunnel, {}), document.body);
  await tick();
  button("Turn on Funnel")?.click();
  expect(confirm).toHaveBeenCalled();
  expect(put).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  button("Turn on Funnel")?.click();
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/system/funnel", { body: { enabled: true } });
  expect(document.querySelector<HTMLInputElement>("input")?.value).toBe("https://pi.tail1.ts.net");
  expect(button("Turn off Funnel")).toBeTruthy();
});

it("explains what is missing and keeps the switch off without Tailscale", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { ...off, tailscaleRunning: false, problem: "Tailscale is not running on this machine." },
    response: new Response(),
  } as never);
  dispose = render(() => createComponent(TailscaleFunnel, {}), document.body);
  await tick();
  expect(document.body.textContent).toContain("Tailscale is not running");
  expect(button("Turn on Funnel")?.disabled).toBe(true);
});
