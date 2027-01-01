import { createComponent, render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import TailscaleHttpsHelp from "./TailscaleHttpsHelp";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
const answer = (data: object) => ({ data, response: new Response() }) as never;
const text = () => document.body.textContent ?? "";

it("shows what is left before a certificate, and folds itself up when nothing is", async () => {
  vi.useFakeTimers();
  const get = vi
    .spyOn(client, "GET")
    .mockResolvedValue(answer({ step: "install", system: "linux" }));
  dispose = render(() => createComponent(TailscaleHttpsHelp, {}), document.body);
  const help = document.querySelector("details");
  await vi.waitFor(() => expect(help?.open).toBe(true));
  expect(document.querySelector("pre")?.textContent).toContain("tailscale.com/install.sh");
  expect(document.querySelector('a[href="/admin/network"]')).not.toBeNull();
  expect(text()).toContain("not in the Tailscale app");

  const running = { step: "running", system: "linux", magicDns: true };
  get.mockResolvedValue(answer({ ...running, httpsAllowed: false }));
  await vi.advanceTimersByTimeAsync(5100);
  await vi.waitFor(() => expect(text()).toContain("MagicDNS: On"));
  expect(text()).toContain("HTTPS: Off");
  expect(document.querySelector("pre")).toBeNull();
  expect(help?.open).toBe(true);

  get.mockResolvedValue(answer({ ...running, httpsAllowed: true }));
  await vi.advanceTimersByTimeAsync(5100);
  await vi.waitFor(() => expect(help?.open).toBe(false));
});
