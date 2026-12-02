import { A } from "@solidjs/router";
import { For, Show } from "solid-js";
import { useI18n } from "../i18n";
import { languageName } from "../utils/metadataLanguages";
import { safeRatingUrl } from "../utils/ratings";

interface Facts {
  trailerUrl?: string | null;
  status?: string | null;
  originalLanguage?: string | null;
  studios?: string[];
  countries?: string[];
  tags?: string[];
  keywords?: string[];
  collections?: { id: number; name: string }[];
}

/** Trailer button and the title's facts: status, language, studios, countries, collections, tags. */
export default function TitleFacts(props: { item: Facts }) {
  const { locale } = useI18n();
  const trailer = () => safeRatingUrl(props.item.trailerUrl);
  const tags = () => [...(props.item.tags ?? []), ...(props.item.keywords ?? [])].slice(0, 24);
  const row = (label: string, value: string) => (
    <>
      <dt style={{ color: "var(--text-muted)" }}>{label}</dt>
      <dd style={{ margin: 0 }}>{value}</dd>
    </>
  );
  return (
    <div style={{ "margin-bottom": "var(--space-6)", "max-width": "800px" }}>
      <Show when={trailer()}>
        {(url) => (
          <a
            href={url()}
            target="_blank"
            rel="noopener noreferrer"
            style={{
              display: "inline-block",
              "margin-bottom": "var(--space-4)",
              padding: "8px 16px",
              border: "1px solid var(--border)",
              "border-radius": "var(--radius-sm)",
              color: "var(--text-primary)",
              "text-decoration": "none",
              "font-weight": "600",
            }}
          >
            ▶ Trailer ↗
          </a>
        )}
      </Show>
      <dl
        style={{
          display: "grid",
          "grid-template-columns": "max-content 1fr",
          gap: "4px 16px",
          margin: 0,
          "font-size": "var(--font-size-sm)",
          color: "var(--text-secondary)",
        }}
      >
        <Show when={props.item.status}>{(s) => row("Status", s())}</Show>
        <Show when={props.item.originalLanguage}>
          {(l) => row("Original language", languageName(l(), locale()))}
        </Show>
        <Show when={props.item.studios?.length}>
          {row("Studios", (props.item.studios ?? []).join(", "))}
        </Show>
        <Show when={props.item.countries?.length}>
          {row("Countries", (props.item.countries ?? []).join(", "))}
        </Show>
        <Show when={props.item.collections?.length}>
          <dt style={{ color: "var(--text-muted)" }}>Collection</dt>
          <dd style={{ margin: 0 }}>
            <For each={props.item.collections}>
              {(c, i) => (
                <>
                  {i() > 0 && ", "}
                  <A href={`/collections?open=${c.id}`}>{c.name}</A>
                </>
              )}
            </For>
          </dd>
        </Show>
      </dl>
      <Show when={tags().length}>
        <ul
          aria-label="Tags"
          style={{
            display: "flex",
            "flex-wrap": "wrap",
            gap: "6px",
            margin: "var(--space-3) 0 0",
            padding: 0,
            "list-style": "none",
          }}
        >
          <For each={tags()}>
            {(tag) => (
              <li
                style={{
                  padding: "2px 10px",
                  "border-radius": "999px",
                  border: "1px solid var(--border)",
                  "font-size": "12px",
                  color: "var(--text-secondary)",
                }}
              >
                {tag}
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}
