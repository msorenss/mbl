import { useNavigate } from "@solidjs/router";
import { createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { usePlayer } from "../context/PlayerContext";
import { formatDuration } from "../utils/time";
import { Button } from "./ui";
import { EmptyState } from "./ui/EmptyState";

type ItemDetailDto = components["schemas"]["ItemDetail"];
type ItemSummary = components["schemas"]["ItemSummary"];

/** "A, B and C" in the reader's words. */
export function names(list: string[]): string {
  if (list.length <= 1) return list[0] ?? "";
  return `${list.slice(0, -1).join(", ")} & ${list[list.length - 1]}`;
}

/** The part to continue in and where: after the last finished one, or the started one. */
export function continueAt(parts: ItemSummary[]): { index: number; startMs: number } | null {
  if (parts.length === 0) return null;
  let lastDone = -1;
  parts.forEach((p, i) => {
    if ((p.viewCount ?? 0) > 0) lastDone = i;
  });
  const started = parts.findIndex((p, i) => i > lastDone && (p.viewOffsetMs ?? 0) > 0);
  if (started >= 0) return { index: started, startMs: parts[started].viewOffsetMs ?? 0 };
  if (lastDone + 1 < parts.length) return { index: lastDone + 1, startMs: 0 };
  return { index: 0, startMs: 0 };
}

/** The title page of a book or an audiobook. */
export default function BookDetail(props: { item: ItemDetailDto; children: ItemSummary[] }) {
  const navigate = useNavigate();
  const { playQueue } = usePlayer();
  const [coverFailed, setCoverFailed] = createSignal(false);
  const isAudio = () => props.item.kind === "audiobook";
  const cover = () => {
    const art = props.item.artwork.find((a) => a.kind === "poster");
    return art && !coverFailed() ? `/api/v1/images/${art.id}?w=500` : null;
  };
  const [manifest] = createResource(
    () => (props.item.kind === "book" ? props.item.id : null),
    async (id) => {
      const { data } = await client.GET("/api/v1/books/{id}", { params: { path: { id } } });
      return data ?? null;
    },
  );
  const parts = () => props.children.filter((c) => c.kind === "track");
  const totalMs = () => parts().reduce((sum, p) => sum + (p.durationMs ?? 0), 0);
  const listenedMs = () =>
    parts().reduce(
      (sum, p) =>
        sum + ((p.viewCount ?? 0) > 0 ? (p.durationMs ?? 0) : Math.max(0, p.viewOffsetMs ?? 0)),
      0,
    );
  const resume = () => continueAt(parts());

  const listen = (from: number, startMs: number) => {
    const list = parts();
    if (list.length === 0) return;
    playQueue(
      list.map((p, i) => ({
        itemId: p.id,
        title: p.title,
        subtitle: props.item.title,
        initialStartMs: i === from ? startMs : 0,
        autoplayNext: true,
        speedKey: `book-${props.item.id}`,
      })),
      from,
    );
  };

  const readLabel = () => {
    const progress = manifest()?.progress;
    if (!progress || progress.finished) return "Read";
    return `Continue reading · ${Math.round(progress.progress * 100)} %`;
  };
  const format = () => manifest()?.format?.toUpperCase();

  return (
    <div class="mbl-book">
      <div class="mbl-book-head">
        <div class="mbl-book-cover">
          <Show
            when={cover()}
            fallback={
              <div class="mbl-book-cover-blank" aria-hidden="true">
                {props.item.title.slice(0, 1)}
              </div>
            }
          >
            {(src) => (
              <img src={src()} alt="" loading="lazy" onError={() => setCoverFailed(true)} />
            )}
          </Show>
        </div>
        <div class="mbl-book-facts">
          <h1>{props.item.title}</h1>
          <Show when={(props.item.authors ?? []).length > 0}>
            <p class="mbl-book-by">by {names(props.item.authors ?? [])}</p>
          </Show>
          <Show when={(props.item.narrators ?? []).length > 0}>
            <p class="mbl-book-by">Read by {names(props.item.narrators ?? [])}</p>
          </Show>
          <p class="mbl-book-meta">
            <Show when={props.item.series}>
              <span>
                {props.item.series}
                {props.item.idx != null ? ` · #${props.item.idx}` : ""}
              </span>
            </Show>
            <Show when={props.item.year}>
              <span>{props.item.year}</span>
            </Show>
            <Show when={isAudio() && totalMs() > 0}>
              <span>{formatDuration(totalMs())}</span>
            </Show>
            <Show when={format()}>
              <span>{format()}</span>
            </Show>
            <Show when={manifest()?.pages}>
              <span>{`${manifest()?.pages} pages`}</span>
            </Show>
          </p>
          <Show when={isAudio() && listenedMs() > 0 && totalMs() > 0}>
            <div
              class="mbl-book-progress"
              role="progressbar"
              aria-label="Listened"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round((listenedMs() / totalMs()) * 100)}
            >
              <span style={{ width: `${Math.min(100, (listenedMs() / totalMs()) * 100)}%` }} />
            </div>
          </Show>
          <div class="mbl-book-actions">
            <Show when={isAudio()}>
              <Button
                size="md"
                disabled={parts().length === 0}
                onClick={() => {
                  const at = resume();
                  if (at) listen(at.index, at.startMs);
                }}
              >
                <span>▶</span>
                <span>
                  {listenedMs() > 0
                    ? `Continue listening · ${parts()[resume()?.index ?? 0]?.title ?? ""}`
                    : "Listen"}
                </span>
              </Button>
            </Show>
            <Show when={!isAudio()}>
              <Button
                size="md"
                disabled={!manifest()}
                onClick={() => navigate(`/read/${props.item.id}`)}
              >
                <span>📖</span>
                <span>{readLabel()}</span>
              </Button>
            </Show>
          </div>
          <Show when={props.item.summary}>
            <p class="mbl-book-summary">{props.item.summary}</p>
          </Show>
          <Show when={props.item.genres.length > 0}>
            <p class="mbl-book-meta">
              <For each={props.item.genres}>{(g) => <span>{g}</span>}</For>
            </p>
          </Show>
        </div>
      </div>

      <Show when={isAudio()}>
        <section class="mbl-book-parts" aria-label="Parts">
          <h2 class="mbl-section-title">Parts</h2>
          <Show
            when={parts().length > 0}
            fallback={<EmptyState title="No parts found" text="Scan the library again." />}
          >
            <ol class="mbl-plain-list">
              <For each={parts()}>
                {(part, i) => (
                  <li class="mbl-book-part">
                    <button type="button" onClick={() => listen(i(), part.viewOffsetMs ?? 0)}>
                      <span class="mbl-book-part-n">{i() + 1}</span>
                      <span class="mbl-book-part-title">{part.title}</span>
                      <span class="mbl-book-part-time">
                        {(part.viewCount ?? 0) > 0
                          ? "✓"
                          : part.durationMs
                            ? formatDuration(part.durationMs)
                            : ""}
                      </span>
                    </button>
                  </li>
                )}
              </For>
            </ol>
          </Show>
        </section>
      </Show>

      <Show when={!isAudio() && (manifest()?.toc ?? []).length > 0}>
        <section class="mbl-book-parts" aria-label="Contents">
          <h2 class="mbl-section-title">Contents</h2>
          <ol class="mbl-plain-list">
            <For each={manifest()?.toc ?? []}>
              {(entry) => (
                <li class="mbl-book-part">
                  <button
                    type="button"
                    onClick={() => navigate(`/read/${props.item.id}?at=${entry.index}`)}
                  >
                    <span class="mbl-book-part-title">{entry.title}</span>
                  </button>
                </li>
              )}
            </For>
          </ol>
        </section>
      </Show>
    </div>
  );
}
