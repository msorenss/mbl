import { A } from "@solidjs/router";
import { createResource, For, type JSX, onCleanup, Show } from "solid-js";
import client from "../../api/client";
import { AppIcon } from "../../components/ui/AppIcon";
import { useI18n } from "../../i18n";
import { ADMIN_AREAS } from "../../utils/adminAreas";
import { formatRelativeTime } from "../../utils/time";

const REFRESH_MS = 15_000;

const formatUptime = (startedAtMs: number): string => {
  const minutes = Math.max(0, Math.floor((Date.now() - startedAtMs) / 60_000));
  const days = Math.floor(minutes / 1440);
  const hours = Math.floor((minutes % 1440) / 60);
  if (days > 0) return `${days} d ${hours} h`;
  if (hours > 0) return `${hours} h ${minutes % 60} min`;
  return `${minutes} min`;
};

/** The admin start page: how the server is doing and what needs attention. */
export default function Overview() {
  const { t } = useI18n();

  const [info] = createResource(async () => (await client.GET("/api/v1/system/info")).data);
  const [update] = createResource(async () => (await client.GET("/api/v1/system/update")).data);
  const [health, { refetch: refetchHealth }] = createResource(
    async () => (await client.GET("/api/v1/system/health")).data,
  );
  const [capacity, { refetch: refetchCapacity }] = createResource(
    async () => (await client.GET("/api/v1/hw/capacity")).data,
  );
  const [libraries] = createResource(async () => (await client.GET("/api/v1/libraries")).data);
  const [requests] = createResource(async () => (await client.GET("/api/v1/requests")).data);
  const [logs, { refetch: refetchLogs }] = createResource(
    async () => (await client.GET("/api/v1/system/logs")).data,
  );

  const timer = window.setInterval(() => {
    if (document.visibilityState !== "visible") return;
    void refetchHealth();
    void refetchCapacity();
    void refetchLogs();
  }, REFRESH_MS);
  onCleanup(() => window.clearInterval(timer));

  // Newest first; a client's 4xx answers (expired sign-ins, missing items) are not server trouble.
  const problems = () =>
    (logs() ?? [])
      .filter((entry) => ["error", "warn"].includes(entry.level.toLowerCase()))
      .filter((entry) => !/ → 4\d\d$/.test(entry.message))
      .sort((a, b) => b.timestampMs - a.timestampMs)
      .slice(0, 5);
  const pendingRequests = () => (requests() ?? []).filter((r) => r.status === "pending").length;
  const lastScan = () => {
    const times = (libraries() ?? [])
      .map((l) => l.lastScannedAt)
      .filter((v): v is number => typeof v === "number");
    return times.length ? Math.max(...times) : null;
  };

  const alerts = (): JSX.Element[] => {
    const list: JSX.Element[] = [];
    const thermal = health()?.thermal;
    if (thermal?.underVoltage || thermal?.underVoltageOccurred)
      list.push(t("Under-voltage was detected. Check the power supply."));
    if (thermal?.currentlyThrottled) list.push(t("The CPU is throttled because it is too hot."));
    if (thermal?.idleJobsPaused)
      list.push(t("Background jobs are paused until the server cools down."));
    if (update()?.updateAvailable)
      list.push(
        <>
          {t("A new version is available:")} {update()?.latestVersion}.{" "}
          <A href="/admin/settings">{t("Update")}</A>
        </>,
      );
    if (libraries() && libraries()?.length === 0)
      list.push(
        <>
          {t("No libraries yet.")} <A href="/libraries">{t("Add a library")}</A>
        </>,
      );
    if (pendingRequests() > 0)
      list.push(
        <>
          {t("Requests waiting for approval:")} {pendingRequests()}.{" "}
          <A href="/requests">{t("Open requests")}</A>
        </>,
      );
    return list;
  };

  const stat = (label: string, value: () => JSX.Element, sub?: () => JSX.Element) => (
    <div class="mbl-stat">
      <span>{t(label)}</span>
      <strong>{value()}</strong>
      <Show when={sub}>
        <small>{sub?.()}</small>
      </Show>
    </div>
  );

  return (
    <div class="mbl-page mbl-overview">
      <header class="mbl-settings-head">
        <h1>{t("Overview")}</h1>
        <p>{t("How the server is doing and what needs your attention.")}</p>
      </header>

      <div class="mbl-stats">
        {stat(
          "Server",
          () => info()?.name ?? "…",
          () => (info() ? `MBL ${info()?.version} · ${info()?.os}/${info()?.arch}` : ""),
        )}
        {stat(
          "Running for",
          () => (info() ? formatUptime(info()?.startedAt ?? Date.now()) : "…"),
          () => t(health()?.status === "ok" ? "Healthy" : (health()?.status ?? "")),
        )}
        {stat(
          "Playing now",
          () => health()?.activePlaybackSessions ?? "…",
          () =>
            capacity()
              ? `${capacity()?.activeVideoSessions} / ${capacity()?.maxVideoSessions} ${t("conversions")}`
              : "",
        )}
        {stat(
          "Temperature",
          () => {
            const temp = health()?.thermal.temperatureC;
            return typeof temp === "number" ? `${Math.round(temp)} °C` : "—";
          },
          () => (capacity() ? `${t("Encoder")}: ${capacity()?.preferredBackend}` : ""),
        )}
        {stat(
          "Libraries",
          () => libraries()?.length ?? "…",
          () => {
            const last = lastScan();
            return last ? `${t("Last scan")} ${formatRelativeTime(last)}` : "";
          },
        )}
      </div>

      <section class="mbl-card-section">
        <h2>{t("Needs attention")}</h2>
        <Show when={alerts().length > 0} fallback={<p>{t("Nothing needs your attention.")}</p>}>
          <ul class="mbl-alerts">
            <For each={alerts()}>{(alert) => <li>{alert}</li>}</For>
          </ul>
        </Show>
      </section>

      <section class="mbl-card-section">
        <div class="mbl-card-head">
          <h2>{t("Recent warnings and errors")}</h2>
          <A href="/admin/logs">{t("All logs")}</A>
        </div>
        <Show
          when={problems().length > 0}
          fallback={<p>{t("No warnings since the server started.")}</p>}
        >
          <ul class="mbl-log-lines">
            <For each={problems()}>
              {(entry) => (
                <li data-level={entry.level.toLowerCase()}>
                  <time>{new Date(entry.timestampMs).toLocaleTimeString()}</time>
                  <span>{entry.message}</span>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </section>

      <section class="mbl-card-section">
        <h2>{t("Administration")}</h2>
        <div class="mbl-link-cards">
          <For each={ADMIN_AREAS}>
            {(area) => (
              <A class="mbl-link-card" href={area.href}>
                <AppIcon name={area.icon} size={20} />
                <span>
                  <strong>{t(area.title)}</strong>
                  <small>{t(area.text)}</small>
                </span>
              </A>
            )}
          </For>
        </div>
      </section>
    </div>
  );
}
