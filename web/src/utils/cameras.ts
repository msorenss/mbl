import { createEffect, createSignal, on, onCleanup } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import type { CameraVideo } from "../components/CameraPlayer";

export type Camera = components["schemas"]["Camera"];
export type CameraEvent = components["schemas"]["CameraEvent"];
export type CameraDay = components["schemas"]["CameraDay"];

const EVENTS_PER_PAGE = 30;

const [settingsSaved, setSettingsSaved] = createSignal(0);

/** Lets the menu ask again who may see the cameras, after an administrator changed it. */
export const refreshCameraAccess = () => setSettingsSaved((n) => n + 1);

/** Whether the menu shows the cameras to this account; undefined until it is known. */
export function useCameraAccess(user: () => number | undefined): () => boolean | undefined {
  const [available, setAvailable] = createSignal<boolean>();
  createEffect(
    on([user, settingsSaved], async ([id, saved], before) => {
      if (id !== before?.[0]) setAvailable(undefined);
      if (id === undefined) return;
      const answer = await client.GET("/api/v1/cameras").catch(() => undefined);
      if (user() === id && settingsSaved() === saved)
        setAvailable(answer?.data?.available === true);
    }),
  );
  return available;
}

/** The cameras this account may see. */
export function useCameras(fallback: () => string) {
  const [cameras, setCameras] = createSignal<Camera[]>([]);
  const [available, setAvailable] = createSignal<boolean>();
  const [problem, setProblem] = createSignal("");
  let gone = false;
  onCleanup(() => {
    gone = true;
  });
  const load = async () => {
    const answer = await client.GET("/api/v1/cameras").catch(() => undefined);
    if (gone) return;
    setProblem(
      answer?.data ? (answer.data.problem ?? "") : apiErrorMessage(answer?.error, fallback()),
    );
    if (!answer?.data) return;
    setAvailable(answer.data.available);
    setCameras(answer.data.cameras);
  };
  void load();
  return { cameras, available, problem, load };
}

/** What the cameras saw, latest first, a page at a time. */
export function useCameraEvents(
  filter: () => { camera?: string; label?: string },
  fallback: () => string,
) {
  const [events, setEvents] = createSignal<CameraEvent[]>();
  const [more, setMore] = createSignal(false);
  const [error, setError] = createSignal("");
  let turn = 0;
  onCleanup(() => {
    turn++;
  });
  const load = async (before?: number) => {
    const mine = ++turn;
    const { camera, label } = filter();
    const query = {
      camera: camera || undefined,
      label: label || undefined,
      before,
      limit: EVENTS_PER_PAGE,
    };
    const answer = await client
      .GET("/api/v1/cameras/events", { params: { query } })
      .catch(() => undefined);
    if (mine !== turn) return;
    setError(answer?.data ? "" : apiErrorMessage(answer?.error, fallback()));
    if (!answer?.data) return;
    const page = answer.data;
    setMore(page.length === EVENTS_PER_PAGE);
    setEvents((old) => (before && old ? [...old, ...page] : page));
  };
  createEffect(
    on(filter, () => {
      setEvents(undefined);
      void load();
    }),
  );
  return { events, more, error, loadMore: () => load(events()?.at(-1)?.start) };
}

export const liveVideo = (camera: Camera): CameraVideo => ({
  title: camera.name,
  camera: camera.id,
  stills: !camera.live,
  open: () =>
    client.POST("/api/v1/cameras/{id}/live", { params: { path: { id: camera.id }, query: {} } }),
});

export const eventVideo = (event: CameraEvent, title: string): CameraVideo => ({
  title,
  open: () =>
    client.POST("/api/v1/cameras/events/{id}/play", { params: { path: { id: event.id } } }),
});

/** An hour of `day` ("2026-12-26") in the time zone of this device. */
export function hourOf(day: string, hour: number): { start: number; end: number } {
  const [year, month, date] = day.split("-").map(Number);
  const start = new Date(year, month - 1, date, hour).getTime();
  return { start, end: start + 3_600_000 };
}

/** The days and hours a camera has recorded, and the chosen day. */
export function useCameraRecordings(camera: () => string, fallback: () => string) {
  const [days, setDays] = createSignal<CameraDay[]>();
  const [day, setDay] = createSignal("");
  const [error, setError] = createSignal("");
  let gone = false;
  onCleanup(() => {
    gone = true;
  });
  createEffect(
    on(camera, async (id) => {
      setDays(undefined);
      setError("");
      const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone;
      const answer = await client
        .GET("/api/v1/cameras/{id}/recordings", {
          params: { path: { id }, query: { timezone } },
        })
        .catch(() => undefined);
      if (gone || id !== camera()) return;
      if (!answer?.data) {
        setError(apiErrorMessage(answer?.error, fallback()));
        return;
      }
      const found = answer.data;
      setDays(found);
      // The same day for the next camera, when that one has it too.
      if (!found.some((d) => d.day === day())) setDay(found[0]?.day ?? "");
    }),
  );
  const hours = () => days()?.find((d) => d.day === day())?.hours ?? [];
  return { days, day, setDay, hours, error };
}

export const dayName = (day: string, locale: string) =>
  new Date(hourOf(day, 12).start).toLocaleDateString(locale, { dateStyle: "full" });

export const hourName = (day: string, hour: number, locale: string) =>
  new Date(hourOf(day, hour).start).toLocaleTimeString(locale, { timeStyle: "short" });

export const recordedVideo = (
  camera: Camera,
  part: { start: number; end: number },
  title: string,
): CameraVideo => ({
  title,
  open: () =>
    client.POST("/api/v1/cameras/{id}/recordings/play", {
      params: { path: { id: camera.id } },
      body: part,
    }),
});

export const eventPicture = (event: CameraEvent) =>
  `/api/v1/cameras/events/${encodeURIComponent(event.id)}/picture?large=true`;

/** Frigate's usual labels in words that are translated. */
export const EVENT_LABELS: Record<string, string> = {
  person: "Person",
  car: "Car",
  bicycle: "Bicycle",
  motorcycle: "Motorcycle",
  dog: "Dog",
  cat: "Cat",
  bird: "Bird",
  package: "Package",
};

export function eventLabel(label: string, t: (text: string) => string): string {
  const known = EVENT_LABELS[label];
  if (known) return t(known);
  const text = label.replaceAll("_", " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}
