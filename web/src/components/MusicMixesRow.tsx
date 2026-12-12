import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import { type MixInfo, mixQueue } from "../api/music";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { useToast } from "../context/ToastContext";
import { useI18n } from "../i18n";
import { HubRow } from "./ui";

type Status = components["schemas"]["MusicAnalysisStatus"];

/** Mixes made from sonic analysis on Home, or how far the analysis has come. */
export default function MusicMixesRow() {
  const { t } = useI18n();
  const { playQueue } = usePlayer();
  const { showToast } = useToast();
  const [mixes, setMixes] = createSignal<MixInfo[]>([]);
  const [status, setStatus] = createSignal<Status | null>(null);
  const [busy, setBusy] = createSignal<string | null>(null);
  onMount(async () => {
    const res = await client.GET("/api/v1/music/mixes").catch(() => undefined);
    const list = (res?.data as MixInfo[] | undefined) ?? [];
    setMixes(list);
    if (list.length === 0) {
      const s = await client.GET("/api/v1/music/analysis").catch(() => undefined);
      setStatus((s?.data as Status | undefined) ?? null);
    }
  });
  const start = async (mix: MixInfo) => {
    setBusy(mix.id);
    try {
      playQueue(await mixQueue(mix.id));
    } catch {
      showToast({ title: "Error", message: "Could not start the mix.", type: "error" });
    } finally {
      setBusy(null);
    }
  };
  const analysing = () => {
    const s = status();
    return s && s.total > 0 && s.analyzed + s.failed < s.total ? s : null;
  };
  return (
    <>
      <Show when={mixes().length > 0}>
        <HubRow title={t("Mixes")}>
          <For each={mixes()}>
            {(mix) => (
              <button
                type="button"
                class="mbl-mix-card"
                disabled={busy() !== null}
                onClick={() => void start(mix)}
                aria-label={`${mix.name}: ${mix.description}`}
              >
                <div class="mbl-mix-art" aria-hidden="true">
                  <For each={mix.preview.slice(0, 4)}>
                    {(track) => (
                      <Show when={track.posterId} fallback={<span />}>
                        <img src={`/api/v1/images/${track.posterId}?w=160`} alt="" loading="lazy" />
                      </Show>
                    )}
                  </For>
                </div>
                <div class="mbl-mix-name">{mix.name}</div>
                <div class="mbl-mix-desc">{mix.description}</div>
              </button>
            )}
          </For>
        </HubRow>
      </Show>
      <Show when={analysing()}>
        {(s) => (
          <p class="mbl-mix-hint">
            {`Analysing your music for radio and mixes: ${s().analyzed} of ${s().total} tracks`}
          </p>
        )}
      </Show>
    </>
  );
}
