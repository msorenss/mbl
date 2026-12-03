/**
 * The MBL Windows app (clients/windows in MBL-Android) shows this web client in WebView2 and adds
 * "MBLWindows/<version>" to the user agent. WebView2 has no Cast support: Google's Cast SDK never
 * becomes available and the Remote Playback API's prompt fails, so Cast is hidden there.
 */
export function isWindowsApp(
  userAgent = typeof navigator === "undefined" ? "" : navigator.userAgent,
) {
  return /\bMBLWindows\//.test(userAgent);
}

/** Whether this browser can offer Cast at all. */
export function canCast(userAgent?: string): boolean {
  return !isWindowsApp(userAgent);
}
