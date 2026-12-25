import { createSignal, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { setBuiltInSource } from "../utils/builtInSources";
import { Button, Row, StatusPill, type StatusTone } from "./ui";

type Status = components["schemas"]["YoutubeStatus"];
type Versions = components["schemas"]["YoutubeVersions"];
type Answer = { data?: Status; error?: unknown };

const versions = (v: Versions) => `yt-dlp ${v.ytDlp} · Python ${v.python} · Deno ${v.deno}`;
const PILL: Record<Status["state"], [string, StatusTone]> = {
  off: ["Off", "neutral"],
  downloading: ["Downloading…", "accent"],
  starting: ["Starting…", "accent"],
  running: ["Running", "ok"],
  failed: ["Not running", "danger"],
};

/**
 * YouTube without Docker: MBL downloads yt-dlp, Python and Deno when the admin turns it on here,
 * and runs them itself. Also updates, an account's cookies, turning off and removing.
 */
export default function YoutubeCard(props: { onChanged?: () => void }) {
  const { t } = useI18n();
  const [status, setStatus] = createSignal<Status>();
  /** WebTV's own switch: nothing plays while it is off. */
  const [webTvOff, setWebTvOff] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [testing, setTesting] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  let timer: ReturnType<typeof setTimeout> | undefined;
  let gone = false;
  let file: HTMLInputElement | undefined;

  const working = () => ["downloading", "starting"].includes(status()?.state ?? "");

  const take = (next: Status) => {
    if (gone) return;
    const before = status()?.state;
    setStatus(next);
    clearTimeout(timer);
    if (working()) timer = setTimeout(load, 1000);
    // MBL tries again by itself.
    else if (next.enabled && next.state === "failed") timer = setTimeout(load, 5000);
    if (before && before !== next.state) props.onChanged?.();
  };
  const load = async () => {
    try {
      const res = await client.GET("/api/v1/plugin-host/youtube");
      if (res.data) take(res.data);
    } catch {
      // The server is away for a moment, perhaps restarting: ask again while something is on.
      if (!gone && working()) timer = setTimeout(load, 5000);
    }
  };
  const loadWebTv = async () => {
    const res = await client.GET("/api/v1/plugins").catch(() => undefined);
    setWebTvOff(res?.data?.find((p) => p.id === "webdrama")?.enabled === false);
  };
  onMount(() => {
    void load();
    void loadWebTv();
  });
  onCleanup(() => {
    gone = true;
    clearTimeout(timer);
  });

  const run = async (work: () => Promise<Answer>, done?: (s: Status) => string) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const res = await work();
      if (!res.data) throw res.error;
      take(res.data);
      setNotice(done?.(res.data) ?? "");
    } catch (cause) {
      setError(apiErrorMessage(cause, t("The plugin action failed.")));
    } finally {
      setBusy(false);
    }
  };

  const enable = (s: Status) => {
    const mb = Math.ceil(s.downloadBytes / 1_000_000);
    if (mb > 0 && !window.confirm(`Turn YouTube on? This downloads about ${mb} MB.`)) return;
    void run(() => client.POST("/api/v1/plugin-host/youtube/enable"));
  };
  const check = () =>
    run(
      () => client.GET("/api/v1/plugin-host/youtube", { params: { query: { refresh: true } } }),
      (s) => (s.update ? "" : t("You have the newest versions.")),
    );
  const test = async () => {
    setBusy(true);
    setTesting(true);
    setError("");
    setNotice("");
    try {
      const res = await client.POST("/api/v1/online/youtube/check");
      if (!res.data) throw res.error;
      if (res.data.ok)
        setNotice(
          `YouTube works. The test video started in ${Math.ceil(res.data.elapsedMs / 1000)} s.`,
        );
      else setError(res.data.problem ?? t("The test video did not play."));
    } catch (cause) {
      setError(apiErrorMessage(cause, t("The test video did not play.")));
    } finally {
      setBusy(false);
      setTesting(false);
    }
  };
  const remove = () => {
    if (!window.confirm(t("Remove YouTube's programs and cookies from this computer?"))) return;
    void run(() => client.DELETE("/api/v1/plugin-host/youtube"));
  };
  const saveCookies = (text: string) =>
    run(() =>
      client.PUT("/api/v1/plugin-host/youtube/cookies", {
        body: text,
        bodySerializer: (body: unknown) => body as BodyInit,
        headers: { "Content-Type": "text/plain" },
      }),
    );

  const turnWebTvOn = async () => {
    setBusy(true);
    setError("");
    try {
      await setBuiltInSource("webdrama", true);
      await loadWebTv();
    } catch (cause) {
      setError(apiErrorMessage(cause, t("The plugin action failed.")));
    } finally {
      setBusy(false);
    }
  };

  const progress = (s: Status) =>
    s.state === "downloading" && s.downloadBytes > 0
      ? `Downloading ${Math.min(100, Math.floor((100 * s.receivedBytes) / s.downloadBytes))} %`
      : t(PILL[s.state][0]);

  return (
    <Show when={status()}>
      {(s) => (
        <article
          class="mbl-card"
          aria-label="YouTube"
          style={{ display: "grid", gap: "10px", padding: "16px" }}
        >
          <Row gap={2} wrap style={{ "justify-content": "space-between" }}>
            <strong>YouTube</strong>
            <span role="status">
              <StatusPill tone={PILL[s().state][1]}>{progress(s())}</StatusPill>
            </span>
          </Row>
          <Show
            when={s().supported}
            fallback={
              <span>
                {t(
                  "MBL cannot run YouTube's programs on this kind of computer. Use the container in the setup guide.",
                )}
              </span>
            }
          >
            <span>
              {t(
                "Play YouTube in WebTV without Docker. MBL downloads yt-dlp, Python and Deno from their makers, checks the files and runs them on this computer.",
              )}
            </span>
            <Show when={!s().enabled && !working()}>
              <span class="mbl-help">
                {t(
                  "They run with MBL's own rights, less shut in than in a container. You are responsible for following YouTube's terms and the copyright law where you live.",
                )}
              </span>
              <Show when={s().hasContainer}>
                <span class="mbl-help">
                  {t(
                    "You have the plugin in a container. It rests while this is on and is used again when you turn this off.",
                  )}
                </span>
              </Show>
            </Show>
            <Show when={s().installed}>
              {(v) => (
                <span class="mbl-help" translate="no">
                  {versions(v())}
                </span>
              )}
            </Show>
            <Show when={s().enabled && s().update}>
              {(v) => (
                <span>
                  <strong>{t("New versions are available.")}</strong>{" "}
                  <span translate="no">{versions(v())}</span>
                </span>
              )}
            </Show>
            <Show when={s().enabled && webTvOff()}>
              <Row gap={2} wrap>
                <span>{t("WebTV is off, so nothing plays yet.")}</span>
                <Button size="sm" disabled={busy()} onClick={turnWebTvOn}>
                  {t("Turn on WebTV")}
                </Button>
              </Row>
            </Show>
            <Show when={s().error ?? s().lastFailure}>
              {(text) => (
                <span role="alert" style={{ color: "var(--danger-text)" }}>
                  {`Last error: ${text()}`}
                </span>
              )}
            </Show>
            <Show when={s().lastFailure}>
              <span class="mbl-help">
                {t(
                  "YouTube refuses videos at times. Look for new versions, or use the container in the setup guide: it can make the tokens YouTube may ask for.",
                )}
              </span>
            </Show>
            <Row gap={2} wrap>
              <Show
                when={s().enabled}
                fallback={
                  <Button disabled={busy() || working()} onClick={() => enable(s())}>
                    {t("Enable YouTube")}
                  </Button>
                }
              >
                <Show when={s().update}>
                  <Button
                    size="sm"
                    disabled={busy() || working()}
                    onClick={() => run(() => client.POST("/api/v1/plugin-host/youtube/update"))}
                  >
                    {t("Update")}
                  </Button>
                </Show>
                <Show when={!s().installed}>
                  <Button size="sm" disabled={busy() || working()} onClick={() => enable(s())}>
                    {t("Enable YouTube")}
                  </Button>
                </Show>
                <Show when={s().state === "running" && !webTvOff()}>
                  <Button size="sm" variant="secondary" disabled={busy()} onClick={test}>
                    {testing() ? t("Testing…") : t("Test with a video")}
                  </Button>
                </Show>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={busy() || working()}
                  onClick={check}
                >
                  {t("Check for updates")}
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={busy() || working()}
                  onClick={() => run(() => client.POST("/api/v1/plugin-host/youtube/disable"))}
                >
                  {t("Turn off")}
                </Button>
              </Show>
              <Show when={s().installed}>
                <Button size="sm" variant="danger" disabled={busy() || working()} onClick={remove}>
                  {t("Remove")}
                </Button>
              </Show>
            </Row>
            <Show when={s().enabled}>
              <details open={s().hasCookies}>
                <summary>{t("Videos that need a sign-in…")}</summary>
                <div style={{ display: "grid", gap: "8px", "margin-top": "8px" }}>
                  <span class="mbl-help">
                    {t(
                      "YouTube asks for a sign-in for some videos. MBL can use an account's cookies (cookies.txt) for those videos only. Use an account made for this, because YouTube may limit it.",
                    )}{" "}
                    <a
                      href="https://github.com/msorenss/mbl/tree/main/plugins/ytdlp-extractor#when-youtube-asks-for-a-sign-in"
                      target="_blank"
                      rel="noreferrer"
                    >
                      {t("How to export cookies")}
                    </a>
                  </span>
                  <Row gap={2} wrap>
                    <Show when={s().hasCookies}>
                      <span>{t("Cookies are saved.")}</span>
                    </Show>
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={busy()}
                      onClick={() => file?.click()}
                    >
                      {t("Choose cookies.txt…")}
                    </Button>
                    <Show when={s().hasCookies}>
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busy()}
                        onClick={() => saveCookies("")}
                      >
                        {t("Remove the cookies")}
                      </Button>
                    </Show>
                    <input
                      ref={file}
                      type="file"
                      accept=".txt,text/plain"
                      aria-label={t("Choose cookies.txt…")}
                      style={{ display: "none" }}
                      onChange={async (e) => {
                        const chosen = e.currentTarget.files?.[0];
                        e.currentTarget.value = "";
                        if (chosen) await saveCookies(await chosen.text());
                      }}
                    />
                  </Row>
                </div>
              </details>
            </Show>
          </Show>
          <Show when={error()}>
            <span role="alert" style={{ color: "var(--danger-text)" }}>
              {error()}
            </span>
          </Show>
          <Show when={notice()}>
            <span role="status">{notice()}</span>
          </Show>
        </article>
      )}
    </Show>
  );
}
