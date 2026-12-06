import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { deviceName } from "../utils/push";
import PushNotices from "./PushNotices";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
const tick = () => new Promise((r) => setTimeout(r, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === text,
  ) as HTMLButtonElement;

it("names browsers by browser and system", () => {
  expect(
    deviceName(
      "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36",
    ),
  ).toBe("Chrome on Android");
  expect(deviceName("Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0")).toBe(
    "Firefox on Linux",
  );
  expect(
    deviceName(
      "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1",
    ),
  ).toBe("Safari on iOS");
});

it("explains when the page is not secure", async () => {
  vi.stubGlobal("isSecureContext", false);
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { publicKey: "k", devices: [] },
    response: new Response(),
  } as never);
  dispose = render(() => <PushNotices />, document.body);
  await tick();
  expect(document.body.textContent).toContain("Notices need MBL to be opened over HTTPS.");
  expect(button("Turn on for this device")).toBeUndefined();
});

it("turns notices on for this browser, lists devices and sends a test", async () => {
  vi.stubGlobal("isSecureContext", true);
  let subscribed: { endpoint: string; toJSON: () => unknown } | null = null;
  const subscribe = vi.fn(async () => {
    subscribed = {
      endpoint: "https://fcm.googleapis.com/fcm/send/me",
      toJSON: () => ({ keys: { p256dh: "BPUB", auth: "AUTH" } }),
    };
    return subscribed;
  });
  const registration = {
    pushManager: { getSubscription: async () => subscribed, subscribe },
  };
  vi.stubGlobal("PushManager", class {});
  vi.stubGlobal("Notification", {
    permission: "default",
    requestPermission: async () => "granted",
  });
  Object.defineProperty(navigator, "serviceWorker", {
    configurable: true,
    value: {
      getRegistration: async () => registration,
      register: vi.fn(),
      ready: Promise.resolve(registration),
    },
  });
  const devices: { endpoint: string; device: string; createdAt: number }[] = [];
  vi.spyOn(client, "GET").mockImplementation((async () => ({
    data: { publicKey: "BAAA", devices: [...devices] },
    response: new Response(),
  })) as never);
  const post = vi.spyOn(client, "POST").mockImplementation((async (path: string) => {
    if (path === "/api/v1/push/subscriptions") {
      devices.push({
        endpoint: "https://fcm.googleapis.com/fcm/send/me",
        device: "x",
        createdAt: 1,
      });
      return { response: new Response(null, { status: 204 }) };
    }
    return { data: { sent: 1, failed: 0 }, response: new Response() };
  }) as never);
  dispose = render(() => <PushNotices />, document.body);
  await tick();
  button("Turn on for this device").click();
  await vi.waitFor(() =>
    expect(document.body.textContent).toContain("Notices are on for this device."),
  );
  expect(subscribe).toHaveBeenCalledWith(expect.objectContaining({ userVisibleOnly: true }));
  expect(post).toHaveBeenCalledWith("/api/v1/push/subscriptions", {
    body: expect.objectContaining({
      endpoint: "https://fcm.googleapis.com/fcm/send/me",
      keys: { p256dh: "BPUB", auth: "AUTH" },
    }),
  });
  await vi.waitFor(() => expect(document.body.textContent).toContain("(this device)"));
  expect(button("Turn off for this device")).toBeTruthy();
  button("Send a test notice").click();
  await vi.waitFor(() => expect(document.body.textContent).toContain("A test notice was sent."));
  delete (navigator as { serviceWorker?: unknown }).serviceWorker;
});
