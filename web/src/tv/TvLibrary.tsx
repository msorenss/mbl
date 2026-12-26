import { useParams } from "@solidjs/router";
import { createEffect, createSignal, For, on, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import { SORT_FIELDS, type SortField, sortBy } from "../utils/librarySort";
import { TvCard } from "./TvCard";
import { useTv } from "./TvShell";

type ItemSummary = components["schemas"]["ItemSummary"];

export default function TvLibrary() {
  const { t } = useI18n();
  const params = useParams();
  const { screenReady, libraries } = useTv();
  const { librarySort, setLibrarySort } = useTheme();
  const sort = () => librarySort(Number(params.id));
  const [items, setItems] = createSignal<ItemSummary[]>([]);
  const [cursor, setCursor] = createSignal<string | null>(null);
  const [loading, setLoading] = createSignal(false);
  const [failed, setFailed] = createSignal(false);
  let version = 0;

  const load = async (more: boolean) => {
    const v = more ? version : ++version;
    setLoading(true);
    setFailed(false);
    if (!more) {
      setItems([]);
      setCursor(null);
    }
    const res = await client
      .GET("/api/v1/libraries/{id}/items", {
        params: {
          path: { id: Number(params.id) },
          query: {
            sort: sort().field,
            order: sort().order,
            limit: 120,
            cursor: more ? (cursor() ?? undefined) : undefined,
          },
        },
      })
      .catch(() => undefined);
    if (v !== version) return;
    setLoading(false);
    if (!res?.data) {
      setFailed(true);
      return;
    }
    setItems((prev) => [...prev, ...res.data.items]);
    setCursor(res.data.nextCursor ?? null);
    if (!more) screenReady();
  };
  createEffect(
    on(
      () => [params.id, sort().field, sort().order].join(),
      () => void load(false),
    ),
  );

  // Choosing the same field again turns the order around.
  const choose = (field: SortField) =>
    setLibrarySort(
      Number(params.id),
      sort().field === field
        ? { field, order: sort().order === "asc" ? "desc" : "asc" }
        : sortBy(field),
    );

  const name = () => libraries().find((l) => String(l.id) === params.id)?.name ?? "";

  return (
    <>
      <section class="tv-row">
        <h2>{name()}</h2>
        <fieldset class="tv-actions tv-sort" aria-label={t("Sort by")}>
          <For each={SORT_FIELDS}>
            {([field, label]) => (
              <button
                type="button"
                class="tv-button"
                classList={{ primary: sort().field === field }}
                aria-pressed={sort().field === field}
                data-tv-focus
                data-tv-key={`sort-${field}`}
                onClick={() => choose(field)}
              >
                {t(label)}
                {sort().field === field ? (sort().order === "asc" ? " ▲" : " ▼") : ""}
              </button>
            )}
          </For>
        </fieldset>
        <Show when={failed()}>
          <p class="tv-note">{t("The library could not be loaded.")}</p>
        </Show>
        <Show when={!loading() && !failed() && items().length === 0}>
          <p class="tv-note">{t("This library is empty.")}</p>
        </Show>
        <div class="tv-grid" data-tv-start>
          <For each={items()}>{(item) => <TvCard item={item} />}</For>
        </div>
      </section>
      <Show when={cursor()}>
        <div class="tv-actions">
          <button
            type="button"
            class="tv-button"
            data-tv-focus
            data-tv-key="more"
            disabled={loading()}
            onClick={() => void load(true)}
          >
            {t("Show more")}
          </button>
        </div>
      </Show>
    </>
  );
}
