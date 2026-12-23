import { A } from "@solidjs/router";
import { createResource, createSignal, For, type JSX, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Row } from "../components/ui";
import { EmptyState } from "../components/ui/EmptyState";
import { PageHeader } from "../components/ui/PageHeader";
import { useAuth } from "../context/AuthContext";
import { useI18n } from "../i18n";

type Stats = components["schemas"]["Statistics"];
type Count = components["schemas"]["StatsCount"];

const RANGES = [7, 30, 90, 365] as const;
const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/** `3 h 20 min`, `45 min`. */
export function hours(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return `${minutes} min`;
  const h = Math.floor(minutes / 60);
  return minutes % 60 ? `${h} h ${minutes % 60} min` : `${h} h`;
}

/** Every day in the range, oldest first, with zero for days without plays. */
export function fillDays(
  perDay: Stats["perDay"],
  days: number,
  today = new Date(),
): Stats["perDay"] {
  const byDay = new Map(perDay.map((d) => [d.day, d]));
  const out: Stats["perDay"] = [];
  for (let i = days - 1; i >= 0; i--) {
    const d = new Date(today.getFullYear(), today.getMonth(), today.getDate() - i);
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    out.push(byDay.get(key) ?? { day: key, plays: 0, playedMs: 0 });
  }
  return out;
}

/** The most watched from the library and from WebTV in one list; only the library's have a page. */
export function mostWatched(stats: Pick<Stats, "topTitles" | "topOnline">) {
  return [
    ...stats.topTitles.map((s) => ({ ...s, itemId: s.itemId as number | undefined, from: "" })),
    ...stats.topOnline.map((s) => ({
      ...s,
      title: s.parentTitle ? `${s.parentTitle} · ${s.title}` : s.title,
      itemId: undefined,
      from: s.site,
    })),
  ]
    .sort((a, b) => b.plays - a.plays || b.playedMs - a.playedMs)
    .slice(0, 15);
}

/** The latest plays from the library and from WebTV, newest first. */
export function latestPlays(stats: Pick<Stats, "recent" | "recentOnline">) {
  return [
    ...stats.recent.map((p) => ({ ...p, itemId: p.itemId as number | undefined, from: "" })),
    ...stats.recentOnline.map((p) => ({ ...p, itemId: undefined, from: p.site })),
  ]
    .sort((a, b) => b.startedAt - a.startedAt)
    .slice(0, 50);
}

/** A title: a link for what is in the library, else its name and the site it came from. */
function Title(props: { name: string; itemId?: number; from: string }) {
  return (
    <Show
      when={props.itemId !== undefined}
      fallback={
        <>
          <span translate="no">{props.name}</span>
          <span class="mbl-muted" translate="no">
            {" "}
            ({props.from || "WebTV"})
          </span>
        </>
      }
    >
      <A href={`/item/${props.itemId}`}>{props.name}</A>
    </Show>
  );
}

const METHOD_NAMES: Record<string, string> = {
  directPlay: "Direct play",
  directStream: "Direct stream",
  transcode: "Transcode",
};
const NETWORK_NAMES: Record<string, string> = {
  lan: "Home network",
  tailnet: "Tailscale",
  wan: "Internet",
};

function Tile(props: { label: string; value: string }) {
  return (
    <div class="mbl-card" style={{ padding: "var(--space-4)" }}>
      <div style={{ "font-size": "var(--font-size-xs)", color: "var(--text-secondary)" }}>
        {props.label}
      </div>
      <div
        style={{ "font-size": "var(--font-size-2xl)", "font-weight": "var(--font-weight-bold)" }}
      >
        {props.value}
      </div>
    </div>
  );
}

/** Vertical bars from a baseline, one series; the value is in each bar's tooltip. */
function Columns(props: { values: number[]; labels: string[]; label: string; every?: number }) {
  const max = () => Math.max(1, ...props.values);
  return (
    <figure style={{ margin: 0 }}>
      <figcaption class="mbl-section-title">{props.label}</figcaption>
      <div
        role="img"
        aria-label={`${props.label}: ${props.values.map((v, i) => `${props.labels[i]} ${v}`).join(", ")}`}
        style={{
          display: "flex",
          "align-items": "flex-end",
          gap: "2px",
          height: "120px",
          "border-bottom": "1px solid var(--border-subtle)",
        }}
      >
        <For each={props.values}>
          {(v, i) => (
            <div
              title={`${props.labels[i()]}: ${v}`}
              style={{
                flex: "1 1 0",
                height: "100%",
                display: "flex",
                "align-items": "flex-end",
              }}
            >
              <div
                style={{
                  width: "100%",
                  height: `${(v / max()) * 100}%`,
                  "min-height": v > 0 ? "2px" : "0",
                  background: "var(--accent)",
                  "border-radius": "4px 4px 0 0",
                }}
              />
            </div>
          )}
        </For>
      </div>
      <div
        aria-hidden="true"
        style={{
          display: "flex",
          gap: "2px",
          "font-size": "var(--font-size-xs)",
          color: "var(--text-muted)",
        }}
      >
        <For each={props.labels}>
          {(l, i) => (
            <span style={{ flex: "1 1 0", "text-align": "center", overflow: "hidden" }}>
              {i() % (props.every ?? 1) === 0 ? l : ""}
            </span>
          )}
        </For>
      </div>
    </figure>
  );
}

/** A ranked list with a bar under each name (share of the largest). */
function Ranked(props: {
  title: string;
  rows: { name: JSX.Element; plays: number; note?: string }[];
}) {
  const max = () => Math.max(1, ...props.rows.map((r) => r.plays));
  return (
    <section class="mbl-card" style={{ padding: "var(--space-4)" }}>
      <h2 class="mbl-section-title">{props.title}</h2>
      <Show when={props.rows.length} fallback={<p class="mbl-muted">—</p>}>
        <ol style={{ margin: 0, padding: 0, "list-style": "none", display: "grid", gap: "8px" }}>
          <For each={props.rows}>
            {(row) => (
              <li>
                <Row gap={2} justify="space-between">
                  <span style={{ overflow: "hidden", "text-overflow": "ellipsis" }}>
                    {row.name}
                  </span>
                  <span style={{ color: "var(--text-secondary)", "white-space": "nowrap" }}>
                    {row.plays}
                    {row.note ? ` · ${row.note}` : ""}
                  </span>
                </Row>
                <div
                  aria-hidden="true"
                  style={{
                    height: "4px",
                    "margin-top": "3px",
                    width: `${(row.plays / max()) * 100}%`,
                    background: "var(--accent)",
                    "border-radius": "2px",
                  }}
                />
              </li>
            )}
          </For>
        </ol>
      </Show>
    </section>
  );
}

const counts = (rows: Count[], names: Record<string, string>, t: (s: string) => string) =>
  rows.map((r) => ({
    name: names[r.key] ? t(names[r.key]) : r.key,
    plays: r.plays,
    note: hours(r.playedMs),
  }));

/**
 * Who watched what, when and how: everyone's plays for administrators (or one person's),
 * your own for everyone else.
 */
export default function Statistics() {
  const { t } = useI18n();
  const auth = useAuth();
  const isAdmin = () => auth.user()?.isAdmin === true;
  const [days, setDays] = createSignal<number>(30);
  const [userId, setUserId] = createSignal<number | null>(null);

  const [users] = createResource(isAdmin, async (admin) =>
    admin ? ((await client.GET("/api/v1/users")).data ?? []) : [],
  );
  const [stats] = createResource(
    () => ({ days: days(), userId: userId() }),
    async (q) => {
      const { data, error } = await client.GET("/api/v1/stats", {
        params: {
          query: {
            days: q.days,
            userId: q.userId ?? undefined,
            utcOffsetMinutes: -new Date().getTimezoneOffset(),
          },
        },
      });
      if (error || !data) throw new Error("statistics");
      return data;
    },
  );

  const dayLabels = (s: Stats) =>
    fillDays(s.perDay, s.days).map((d) => d.day.slice(5).replace("-", "/"));

  return (
    <div class="mbl-stack">
      <PageHeader
        title={t("Statistics")}
        intro={t(
          isAdmin()
            ? "What has been watched, by whom, on which devices and how it was delivered."
            : "What you have watched and on which devices.",
        )}
      />
      <div style={{ display: "flex", gap: "var(--space-3)", "flex-wrap": "wrap" }}>
        <label>
          {t("Period")}{" "}
          <select value={days()} onChange={(e) => setDays(Number(e.currentTarget.value))}>
            <For each={RANGES}>{(d) => <option value={d}>{t(`Last ${d} days`)}</option>}</For>
          </select>
        </label>
        <Show when={isAdmin()}>
          <label>
            {t("User")}{" "}
            <select
              value={userId() ?? ""}
              onChange={(e) =>
                setUserId(e.currentTarget.value ? Number(e.currentTarget.value) : null)
              }
            >
              <option value="">{t("Everyone")}</option>
              <For each={users() ?? []}>
                {(u) => <option value={u.id}>{u.displayName || u.username}</option>}
              </For>
            </select>
          </label>
        </Show>
      </div>

      <Show
        when={!stats.error}
        fallback={<EmptyState title={t("Statistics could not be loaded")} />}
      >
        <Show when={stats()} fallback={<EmptyState title={t("Statistics")} loading />}>
          {(s) => (
            <Show
              when={s().totals.plays > 0}
              fallback={
                <EmptyState
                  title={t("Nothing played in this period")}
                  text={t("Plays are counted from when they start playing.")}
                />
              }
            >
              <div class="mbl-card-grid">
                <Tile label={t("Plays")} value={String(s().totals.plays)} />
                <Tile label={t("Time watched")} value={hours(s().totals.playedMs)} />
                <Tile label={t("Titles")} value={String(s().totals.titles)} />
                <Show when={!s().userId}>
                  <Tile label={t("People")} value={String(s().totals.users)} />
                </Show>
              </div>

              <section class="mbl-card" style={{ padding: "var(--space-4)" }}>
                <Columns
                  label={t("Plays per day")}
                  values={fillDays(s().perDay, s().days).map((d) => d.plays)}
                  labels={dayLabels(s())}
                  every={Math.max(1, Math.ceil(s().days / 8))}
                />
              </section>

              <div class="mbl-card-grid">
                <section class="mbl-card" style={{ padding: "var(--space-4)" }}>
                  <Columns
                    label={t("By time of day")}
                    values={s().perHour}
                    labels={s().perHour.map((_, h) => String(h))}
                    every={3}
                  />
                </section>
                <section class="mbl-card" style={{ padding: "var(--space-4)" }}>
                  <Columns
                    label={t("By day of the week")}
                    values={s().perWeekday}
                    labels={WEEKDAYS.map((d) => t(d))}
                  />
                </section>
              </div>

              <div class="mbl-card-grid">
                <Ranked
                  title={t("Most watched")}
                  rows={mostWatched(s()).map((title) => ({
                    name: <Title name={title.title} itemId={title.itemId} from={title.from} />,
                    plays: title.plays,
                    note: hours(title.playedMs),
                  }))}
                />
                <Show when={s().topUsers.length}>
                  <Ranked
                    title={t("Most active")}
                    rows={s().topUsers.map((u) => ({
                      name: u.name,
                      plays: u.plays,
                      note: hours(u.playedMs),
                    }))}
                  />
                </Show>
                <Ranked title={t("Devices")} rows={counts(s().devices, {}, t)} />
                <Ranked title={t("Playback method")} rows={counts(s().methods, METHOD_NAMES, t)} />
                <Show when={s().reasons.length}>
                  <Ranked title={t("Why it was converted")} rows={counts(s().reasons, {}, t)} />
                </Show>
                <Ranked title={t("Where from")} rows={counts(s().networks, NETWORK_NAMES, t)} />
              </div>

              <section class="mbl-card" style={{ padding: "var(--space-4)" }}>
                <h2 class="mbl-section-title">{t("Recent plays")}</h2>
                <table class="mbl-table">
                  <thead>
                    <tr>
                      <th>{t("Title")}</th>
                      <Show when={!s().userId}>
                        <th>{t("User")}</th>
                      </Show>
                      <th>{t("Device")}</th>
                      <th>{t("Playback method")}</th>
                      <th>{t("Started")}</th>
                      <th>{t("Played")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    <For each={latestPlays(s())}>
                      {(p) => (
                        <tr>
                          <td class="mbl-table-title" data-label={t("Title")}>
                            <Title
                              name={p.parentTitle ? `${p.parentTitle} · ${p.title}` : p.title}
                              itemId={p.itemId}
                              from={p.from}
                            />
                          </td>
                          <Show when={!s().userId}>
                            <td data-label={t("User")}>{p.userName}</td>
                          </Show>
                          <td data-label={t("Device")}>{p.device ?? "—"}</td>
                          <td data-label={t("Playback method")}>
                            {t(METHOD_NAMES[p.method ?? ""] ?? p.method ?? "—")}
                          </td>
                          <td data-label={t("Started")}>
                            {new Date(p.startedAt).toLocaleString([], {
                              dateStyle: "short",
                              timeStyle: "short",
                            })}
                          </td>
                          <td data-label={t("Played")}>{hours(p.playedMs)}</td>
                        </tr>
                      )}
                    </For>
                  </tbody>
                </table>
              </section>
            </Show>
          )}
        </Show>
      </Show>
    </div>
  );
}
