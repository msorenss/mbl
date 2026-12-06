import { createSignal, Show } from "solid-js";
import type { components } from "../api/schema";
import { frameUrl } from "../utils/frameUrl";

type ItemSummary = components["schemas"]["ItemSummary"];

/** Progress through a started title, 0–100, or null when it has not been started. */
export function progressPercent(item: Pick<ItemSummary, "viewOffsetMs" | "durationMs">) {
  if (!item.viewOffsetMs || !item.durationMs) return null;
  return Math.min(100, Math.max(1, (item.viewOffsetMs / item.durationMs) * 100));
}

export function episodeLabel(item: Pick<ItemSummary, "kind" | "idx" | "parentIdx">) {
  return item.kind === "episode" && item.idx != null && item.parentIdx != null
    ? `S${item.parentIdx} · E${item.idx}`
    : null;
}

/** A poster (or, with `wide`, a 16:9 picture) that opens the title's TV page. */
export function TvCard(props: { item: ItemSummary; wide?: boolean; key?: string }) {
  const [failed, setFailed] = createSignal(false);
  const src = () => {
    const it = props.item;
    if (props.wide) {
      if (it.thumbId) return `/api/v1/images/${it.thumbId}?w=480`;
      if (it.backdropId) return `/api/v1/images/${it.backdropId}?w=480`;
      return frameUrl(it) ?? null;
    }
    return it.posterId ? `/api/v1/images/${it.posterId}?w=320` : null;
  };
  const meta = () => episodeLabel(props.item) ?? (props.item.year ? String(props.item.year) : "");
  return (
    <a
      href={`/tv/item/${props.item.id}`}
      class={props.wide ? "tv-wide" : "tv-card"}
      data-tv-focus
      data-tv-key={props.key ?? `item-${props.item.id}`}
    >
      <Show
        when={src() && !failed()}
        fallback={<div class="tv-art missing">{props.item.title}</div>}
      >
        <img
          class="tv-art"
          src={src() as string}
          alt=""
          loading="lazy"
          onError={() => setFailed(true)}
        />
      </Show>
      <Show when={progressPercent(props.item)}>
        {(pct) => (
          <div class="tv-progress" style={{ top: props.wide ? "auto" : undefined }}>
            <span style={{ width: `${pct()}%` }} />
          </div>
        )}
      </Show>
      <div class="tv-caption">
        <span class="title">{props.item.title}</span>
        <span class="meta">{meta()}</span>
      </div>
    </a>
  );
}
