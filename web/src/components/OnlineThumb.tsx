import { createSignal, Show } from "solid-js";
import type { components } from "../api/schema";
import { clock } from "../utils/clips";

type Source = components["schemas"]["OnlineSource"];

/** A WebTV video's picture with its length; only the length when there is no picture (any more). */
export function OnlineThumb(props: { source: Source; width?: string }) {
  const [failed, setFailed] = createSignal(false);
  return (
    <Show
      when={!failed() && props.source.thumbnail}
      fallback={
        <Show when={props.source.durationMs}>
          {(ms) => (
            <span style={{ "font-size": "12px", color: "var(--text-muted)" }}>{clock(ms())}</span>
          )}
        </Show>
      }
    >
      {(picture) => (
        <div
          style={{
            position: "relative",
            width: props.width ?? "168px",
            "max-width": "100%",
            "aspect-ratio": "16 / 9",
            "flex-shrink": "0",
            overflow: "hidden",
            "border-radius": "var(--radius-sm)",
            background: "var(--bg-overlay)",
          }}
        >
          <img
            src={picture()}
            alt=""
            loading="lazy"
            onError={() => setFailed(true)}
            style={{ width: "100%", height: "100%", "object-fit": "cover" }}
          />
          <Show when={props.source.durationMs}>
            {(ms) => (
              <span
                style={{
                  position: "absolute",
                  right: "4px",
                  bottom: "4px",
                  padding: "1px 5px",
                  "font-size": "11px",
                  "font-weight": "600",
                  "border-radius": "4px",
                  background: "rgba(0, 0, 0, 0.8)",
                  color: "#fff",
                }}
              >
                {clock(ms())}
              </span>
            )}
          </Show>
        </div>
      )}
    </Show>
  );
}

/** "Channel · 1 May 2024", as much of it as is known. */
export function onlineFacts(source: Source, locale: string): string {
  return [
    source.channel,
    source.publishedAt
      ? new Date(source.publishedAt).toLocaleDateString(locale, {
          year: "numeric",
          month: "short",
          day: "numeric",
        })
      : undefined,
  ]
    .filter(Boolean)
    .join(" · ");
}
