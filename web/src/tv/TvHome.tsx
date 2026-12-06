import { createEffect, createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { TvCard } from "./TvCard";
import { useTv } from "./TvShell";

type Hub = components["schemas"]["Hub"];

/** Rows that show 16:9 pictures (where you are in an episode matters more than its poster). */
export const WIDE_HUBS = new Set(["continueWatching", "upNext"]);

export default function TvHome() {
  const { t } = useI18n();
  const { screenReady } = useTv();
  const { playbackRevision } = usePlayer();
  const [hubs, setHubs] = createSignal<Hub[] | null>(null);
  const [failed, setFailed] = createSignal(false);

  const load = async () => {
    const res = await client.GET("/api/v1/hubs/home").catch(() => undefined);
    if (!res?.data) {
      setFailed(true);
      return;
    }
    setHubs((res.data as Hub[]).filter((h) => h.items.length > 0));
    screenReady();
  };
  onMount(load);
  createEffect(() => {
    if (playbackRevision() > 0) void load();
  });

  const title = (hub: Hub) =>
    hub.key === "continueWatching"
      ? t("continueWatching")
      : hub.key === "upNext"
        ? t("upNext")
        : hub.title;

  return (
    <>
      <Show when={failed()}>
        <p class="tv-note">{t("Home could not be loaded. Reload to try again.")}</p>
      </Show>
      <Show when={hubs()?.length === 0}>
        <p class="tv-note">{t("Nothing here yet. Add a library on the server first.")}</p>
      </Show>
      <For each={hubs() ?? []}>
        {(hub) => (
          <section class="tv-row">
            <h2>{title(hub)}</h2>
            <div class="tv-strip">
              <For each={hub.items}>
                {(item) => (
                  <TvCard item={item} wide={WIDE_HUBS.has(hub.key)} key={`${hub.key}-${item.id}`} />
                )}
              </For>
            </div>
          </section>
        )}
      </For>
    </>
  );
}
