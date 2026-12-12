import { A } from "@solidjs/router";
import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { HubRow } from "./ui";

type Reading = components["schemas"]["ReadingItem"];

/** "Continue reading" on Home: books started and not finished, the latest first. */
export default function ContinueReadingRow() {
  const { t } = useI18n();
  const [books, setBooks] = createSignal<Reading[]>([]);
  onMount(async () => {
    const res = await client.GET("/api/v1/books/reading").catch(() => undefined);
    setBooks((res?.data as Reading[] | undefined) ?? []);
  });
  return (
    <Show when={books().length > 0}>
      <HubRow title={t("Continue reading")}>
        <For each={books()}>
          {(book) => (
            <A
              href={`/read/${book.item.id}`}
              class="mbl-reading-card"
              aria-label={`${book.item.title} · ${Math.round(book.progress * 100)} %`}
            >
              <Show
                when={book.item.posterId}
                fallback={<div class="mbl-book-cover-blank">{book.item.title.slice(0, 1)}</div>}
              >
                <img src={`/api/v1/images/${book.item.posterId}?w=300`} alt="" loading="lazy" />
              </Show>
              <div class="mbl-book-progress" aria-hidden="true">
                <span style={{ width: `${Math.round(book.progress * 100)}%` }} />
              </div>
              <div class="mbl-reading-card-title">{book.item.title}</div>
            </A>
          )}
        </For>
      </HubRow>
    </Show>
  );
}
