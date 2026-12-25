import { createSignal, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { Button, Row, StatusPill, type StatusTone } from "./ui";

type Status = components["schemas"]["SearxngStatus"];
type Versions = components["schemas"]["SearxngVersions"];
type Answer = { data?: Status; error?: unknown };

const PATH = "/api/v1/plugin-host/searxng";
const versions = (v: Versions) => `SearXNG ${v.searxng} · Python ${v.python}`;
const PILL: Record<Status["state"], [string, StatusTone]> = {
  off: ["Off", "neutral"],
  downloading: ["Downloading…", "accent"],
  starting: ["Starting…", "accent"],
  running: ["Running", "ok"],
  failed: ["Not running", "danger"],
};

/**
 * WebTV's web search without Docker: MBL downloads SearXNG and Python when the admin turns it on
 * here, and runs it itself. Also updates, turning off and removing.
 */
export default function SearxngCard(props: { onChanged?: () => void }) {
  const { t } = useI18n();
  const [status, setStatus] = createSignal<Status>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  let timer: ReturnType<typeof setTimeout> | undefined;
  let gone = false;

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
      const res = await client.GET(PATH);
      if (res.data) take(res.data);
    } catch {
      // The server is away for a moment, perhaps restarting: ask again while something is on.
      if (!gone && working()) timer = setTimeout(load, 5000);
    }
  };
  onMount(() => void load());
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
    if (mb > 0 && !window.confirm(`Turn SearXNG on? This downloads about ${mb} MB.`)) return;
    void run(() => client.POST(`${PATH}/enable`));
  };
  const check = () =>
    run(
      () => client.GET(PATH, { params: { query: { refresh: true } } }),
      (s) => (s.update ? "" : t("You have the newest versions.")),
    );
  const remove = () => {
    if (!window.confirm(t("Remove SearXNG from this computer?"))) return;
    void run(() => client.DELETE(PATH));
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
          aria-label="SearXNG"
          style={{ display: "grid", gap: "10px", padding: "16px" }}
        >
          <Row gap={2} wrap style={{ "justify-content": "space-between" }}>
            <strong>SearXNG</strong>
            <span role="status">
              <StatusPill tone={PILL[s().state][1]}>{progress(s())}</StatusPill>
            </span>
          </Row>
          <Show
            when={s().supported}
            fallback={
              <span>
                {t(
                  "MBL cannot run SearXNG on this kind of computer. Use the container in the setup guide.",
                )}
              </span>
            }
          >
            <span>
              {t(
                "Search the web in WebTV without Docker. MBL downloads SearXNG and Python from their makers, checks the files and runs them on this computer.",
              )}
            </span>
            <Show when={s().hasOther}>
              <span class="mbl-help">
                {t(
                  "The SearXNG address in WebTV's search settings rests while this is on and is used again when you turn this off.",
                )}
              </span>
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
            <Show when={s().enabled && !s().chosen}>
              <span>
                {t(
                  "WebTV's search settings have another search engine, so SearXNG is not asked. Choose Automatic there.",
                )}
              </span>
            </Show>
            <Show when={s().error}>
              {(text) => (
                <span role="alert" style={{ color: "var(--danger-text)" }}>
                  {`Last error: ${text()}`}
                </span>
              )}
            </Show>
            <Row gap={2} wrap>
              <Show
                when={s().enabled && s().installed}
                fallback={
                  <Button disabled={busy() || working()} onClick={() => enable(s())}>
                    {t("Enable SearXNG")}
                  </Button>
                }
              >
                <Show when={s().update}>
                  <Button
                    size="sm"
                    disabled={busy() || working()}
                    onClick={() => run(() => client.POST(`${PATH}/update`))}
                  >
                    {t("Update")}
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
              </Show>
              <Show when={s().enabled}>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={busy() || working()}
                  onClick={() => run(() => client.POST(`${PATH}/disable`))}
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
