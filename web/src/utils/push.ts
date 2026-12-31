import client from "../api/client";
import { serverReason } from "../api/errors";
import { isWindowsApp } from "./hostApp";

/** Why notices cannot be turned on in this browser, or null when they can. */
export function pushProblem(): string | null {
  if (typeof window === "undefined") return "Not available here.";
  // WebView2 has every interface for notices but always refuses the permission.
  if (isWindowsApp()) return "This browser cannot show notices from websites.";
  if (!window.isSecureContext) return "Notices need MBL to be opened over HTTPS.";
  const ua = navigator.userAgent;
  const ios =
    /iPhone|iPad|iPod/i.test(ua) ||
    (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const standalone =
    window.matchMedia?.("(display-mode: standalone)")?.matches ||
    Boolean((navigator as Navigator & { standalone?: boolean }).standalone);
  if (
    !("serviceWorker" in navigator) ||
    !("PushManager" in window) ||
    typeof Notification === "undefined"
  ) {
    return ios && !standalone
      ? "On iPhone and iPad, add MBL to the Home Screen first and open it from there."
      : "This browser cannot show notices from websites.";
  }
  return null;
}

/** A short name for this browser, such as "Firefox on Android". */
export function deviceName(ua = navigator.userAgent): string {
  const browser = /Edg\//.test(ua)
    ? "Edge"
    : /Firefox\//.test(ua)
      ? "Firefox"
      : /Chrome\//.test(ua)
        ? "Chrome"
        : /Safari\//.test(ua)
          ? "Safari"
          : "Browser";
  const system = /Android/.test(ua)
    ? "Android"
    : /iPhone|iPad|iPod/.test(ua)
      ? "iOS"
      : /Windows/.test(ua)
        ? "Windows"
        : /Mac OS X/.test(ua)
          ? "macOS"
          : /Linux/.test(ua)
            ? "Linux"
            : "";
  return system ? `${browser} on ${system}` : browser;
}

function keyBytes(base64url: string): Uint8Array {
  const base64 = base64url.replace(/-/g, "+").replace(/_/g, "/");
  const raw = atob(base64 + "=".repeat((4 - (base64.length % 4)) % 4));
  return Uint8Array.from(raw, (c) => c.charCodeAt(0));
}

async function registration(): Promise<ServiceWorkerRegistration> {
  const existing = await navigator.serviceWorker.getRegistration("/");
  if (!existing) await navigator.serviceWorker.register("/sw.js", { scope: "/" });
  return navigator.serviceWorker.ready;
}

/** This browser's current push subscription, if any. */
export async function currentSubscription(): Promise<PushSubscription | null> {
  if (pushProblem()) return null;
  const existing = await navigator.serviceWorker.getRegistration("/");
  return (await existing?.pushManager.getSubscription()) ?? null;
}

async function save(subscription: PushSubscription): Promise<void> {
  const json = subscription.toJSON();
  const result = await client.POST("/api/v1/push/subscriptions", {
    body: {
      endpoint: subscription.endpoint,
      keys: { p256dh: json.keys?.p256dh ?? "", auth: json.keys?.auth ?? "" },
      device: deviceName(),
    },
  });
  if (!result.response.ok) {
    const message = serverReason(result.error);
    throw new Error(
      message?.replace(/^[a-z_]+:\s*/, "") || "The server did not accept this browser.",
    );
  }
}

/** Ask for permission, subscribe this browser with the server's key and register it. */
export async function enablePush(): Promise<void> {
  const problem = pushProblem();
  if (problem) throw new Error(problem);
  const permission = await Notification.requestPermission();
  if (permission !== "granted") {
    throw new Error(
      "Notices are blocked for this site. Allow them in the browser's site settings.",
    );
  }
  const status = await client.GET("/api/v1/push");
  if (!status.data) throw new Error("Could not reach the server.");
  const key = keyBytes(status.data.publicKey);
  const reg = await registration();
  let subscription = await reg.pushManager.getSubscription();
  // A subscription made for another server key cannot receive this server's notices.
  const current = subscription?.options.applicationServerKey;
  if (subscription && current && !sameKey(new Uint8Array(current), key)) {
    await subscription.unsubscribe();
    subscription = null;
  }
  subscription ??= await reg.pushManager.subscribe({
    userVisibleOnly: true,
    applicationServerKey: key as BufferSource,
  });
  await save(subscription);
}

function sameKey(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((v, i) => v === b[i]);
}

/** Stop notices in this browser. */
export async function disablePush(): Promise<void> {
  const subscription = await currentSubscription();
  if (!subscription) return;
  await client.DELETE("/api/v1/push/subscriptions", { body: { endpoint: subscription.endpoint } });
  await subscription.unsubscribe();
}

/** Re-send this browser's subscription (after sign-in, or if the server lost it). */
export async function refreshPush(): Promise<boolean> {
  const subscription = await currentSubscription();
  if (!subscription || Notification.permission !== "granted") return false;
  await save(subscription);
  return true;
}
