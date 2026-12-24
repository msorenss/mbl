import { afterEach, expect, it, vi } from "vitest";
import { pushProblem } from "./push";

afterEach(() => vi.unstubAllGlobals());

/** A browser with everything web notices need, opened over HTTPS. */
function browser(userAgent: string) {
  vi.stubGlobal("isSecureContext", true);
  vi.stubGlobal("PushManager", class {});
  vi.stubGlobal("Notification", class {});
  vi.stubGlobal("navigator", {
    userAgent,
    platform: "Win32",
    maxTouchPoints: 0,
    serviceWorker: {},
  });
}

it("does not offer notices in the Windows app, which always refuses them", () => {
  const edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/159.0.0.0 Edg/159.0.0.0";
  browser(edge);
  expect(pushProblem()).toBeNull();
  browser(`${edge} MBLWindows/0.2.0`);
  expect(pushProblem()).toBe("This browser cannot show notices from websites.");
  // Also over plain HTTP: opening MBL over HTTPS would not help there.
  vi.stubGlobal("isSecureContext", false);
  expect(pushProblem()).toBe("This browser cannot show notices from websites.");
});
