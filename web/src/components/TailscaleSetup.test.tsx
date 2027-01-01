import { createComponent, render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import TailscaleSetup from "./TailscaleSetup";

let dispose: (() => void) | undefined;
beforeEach(() => {
  URL.createObjectURL = vi.fn(() => "blob:qr");
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
const ok = (data: unknown) => ({ data, response: new Response() }) as never;
const step = (name: string, more = {}) => ({
  step: name,
  system: "windows",
  authUrl: null,
  address: null,
  httpsAllowed: false,
  magicDns: false,
  stopsAtSignOut: false,
  ...more,
});
const onStep = vi.fn();
const show = () => {
  dispose = render(() => createComponent(TailscaleSetup, { onStep }), document.body);
};
const text = () => document.body.textContent ?? "";
const press = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === label)?.click();

it("signs the server in with a code for the phone and then shows its address", async () => {
  vi.useFakeTimers();
  const get = vi.spyOn(client, "GET").mockResolvedValue(ok(step("signIn")));
  const post = vi
    .spyOn(client, "POST")
    .mockImplementation(((path: string) =>
      Promise.resolve(
        path === "/api/v1/qr"
          ? ok(new Blob(["<svg/>"]))
          : ok(step("signIn", { authUrl: "https://login.example.com/a/1" })),
      )) as never);
  show();
  await vi.waitFor(() => expect(text()).toContain("MBL never sees your password"));
  press("Connect");
  await vi.waitFor(() => expect(document.querySelector("img")).not.toBeNull());
  expect(post).toHaveBeenCalledWith("/api/v1/system/tailscale");
  expect(document.querySelector("a")?.href).toBe("https://login.example.com/a/1");

  // Approved on the phone: the page notices by itself, and then stops asking.
  get.mockResolvedValue(
    ok(step("running", { address: "http://pc.tail1.ts.net:8420", httpsAllowed: true })),
  );
  await vi.advanceTimersByTimeAsync(3100);
  await vi.waitFor(() => expect(text()).toContain("http://pc.tail1.ts.net:8420"));
  expect(text()).not.toContain("MagicDNS");
  // The Funnel card below follows along.
  expect(onStep.mock.calls).toEqual([["signIn"], ["running"]]);
  const asked = get.mock.calls.length;
  await vi.advanceTimersByTimeAsync(10_000);
  expect(get.mock.calls.length).toBe(asked);
});

it("offers the right way to install it", async () => {
  const get = vi.spyOn(client, "GET").mockResolvedValue(ok(step("install")));
  show();
  await vi.waitFor(() => expect(text()).toContain("Download Tailscale"));
  expect(document.querySelector("pre")).toBeNull();
  dispose?.();
  get.mockResolvedValue(ok(step("install", { system: "linux" })));
  show();
  await vi.waitFor(() => expect(document.querySelector("pre")).not.toBeNull());
  expect(document.querySelector("pre")?.textContent).toContain("--operator=mbl");
  dispose?.();
  // One in a container would keep the new one from starting.
  get.mockResolvedValue(ok(step("otherRunning", { system: "linux" })));
  show();
  await vi.waitFor(() => expect(text()).toContain("Another Tailscale already runs"));
  expect(document.querySelector("pre")).not.toBeNull();
});

it("asks only for what the tailnet lacks", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(ok(step("running", { magicDns: true })));
  show();
  await vi.waitFor(() => expect(text()).toContain("MagicDNS is already on"));
  expect(text()).not.toContain("turn on MagicDNS");
});

it("says what is left when it runs", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(ok(step("running", { stopsAtSignOut: true })));
  const post = vi.spyOn(client, "POST").mockResolvedValue(ok(step("running")));
  show();
  await vi.waitFor(() => expect(text()).toContain("nobody is signed in to Windows"));
  expect(text()).toContain("MagicDNS");
  press("Keep Tailscale running");
  await vi.waitFor(() => expect(text()).not.toContain("nobody is signed in to Windows"));
  expect(post).toHaveBeenCalledWith("/api/v1/system/tailscale");
});
