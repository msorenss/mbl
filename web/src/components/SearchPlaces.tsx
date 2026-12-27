import { createSignal, For, Show } from "solid-js";
import type { components } from "../api/schema";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import { type FoundIn, placeName, type useSearchEverywhere } from "../utils/searchEverywhere";
import { webUrl } from "../utils/webUrl";
import { isOnlinePlayable } from "./OnlineSearch";
import { OnlineThumb, onlineFacts } from "./OnlineThumb";
import { Button } from "./ui";

type Source = components["schemas"]["OnlineSource"];
/** Videos shown before "Show more". */
const FIRST = 6;
const quiet = { color: "var(--text-secondary)", "font-size": "13px" } as const;

/** Which places the search asks beside the libraries; saved on the account. */
export function SearchPlaces(props: { search: ReturnType<typeof useSearchEverywhere> }) {
  const { t } = useI18n();
  return (
    <Show when={props.search.places().length > 0}>
      <fieldset
        aria-label={t("Where to search")}
        style={{
          display: "flex",
          "flex-wrap": "wrap",
          gap: "8px",
          margin: "12px 0 0",
          padding: 0,
          border: "none",
          background: "none",
        }}
      >
        <For each={props.search.places()}>
          {(id) => (
            <Button
              type="button"
              size="sm"
              variant={props.search.isOn(id) ? "primary" : "secondary"}
              aria-pressed={props.search.isOn(id)}
              onClick={() => props.search.toggle(id)}
            >
              {props.search.isOn(id) ? "✓ " : ""}
              {placeName(t, id)}
            </Button>
          )}
        </For>
      </fieldset>
    </Show>
  );
}

/** The videos WebTV found. */
export function WebTvFound(props: {
  found: NonNullable<FoundIn["webtv"]>;
  onPlay: (source: Source) => void;
}) {
  const { t } = useI18n();
  const { locale } = useTheme();
  const [all, setAll] = createSignal(false);
  const videos = () => props.found.videos ?? [];
  const shown = () => (all() ? videos() : videos().slice(0, FIRST));
  return (
    <section
      aria-label={t("webtv")}
      aria-busy={props.found.videos === undefined}
      style={{ "margin-bottom": "24px" }}
    >
      <h2 style={{ margin: "0 0 4px", "font-size": "17px" }}>{t("webtv")}</h2>
      <Show when={props.found.videos === undefined}>
        <p role="status" style={quiet}>
          {t("Searching…")}
        </p>
      </Show>
      <Show when={props.found.warning}>
        <p role="status" style={quiet}>
          {props.found.warning}
        </p>
      </Show>
      <Show when={props.found.videos?.length === 0 && !props.found.warning}>
        <p style={quiet}>{t("No results found")}</p>
      </Show>
      <ul style={{ margin: 0, padding: 0, "list-style": "none" }}>
        <For each={shown()}>
          {(source) => (
            <li
              style={{
                display: "flex",
                "flex-wrap": "wrap",
                "align-items": "center",
                gap: "12px",
                padding: "10px 0",
                "border-bottom": "1px solid var(--border)",
              }}
            >
              <OnlineThumb source={source} width="120px" />
              <div style={{ flex: "1 1 220px", "min-width": "0", "overflow-wrap": "anywhere" }}>
                <div style={{ "font-weight": "600" }}>{source.title}</div>
                <div style={quiet}>
                  {[new URL(source.url).hostname, onlineFacts(source, locale())]
                    .filter(Boolean)
                    .join(" · ")}
                </div>
              </div>
              {/* Another page may still have a video MBL finds, but nothing is promised. */}
              <Show when={!isOnlinePlayable(source)}>
                <a
                  href={webUrl(source.url)}
                  target="_blank"
                  rel="noopener noreferrer"
                  style={{ color: "var(--accent-text)", "font-size": "13px" }}
                >
                  {t("onlineOpen")}
                </a>
              </Show>
              <Button
                size="sm"
                variant={isOnlinePlayable(source) ? "primary" : "secondary"}
                onClick={() => props.onPlay(source)}
              >
                ▶ {t("onlinePlay")}
              </Button>
            </li>
          )}
        </For>
      </ul>
      <Show when={shown().length < videos().length}>
        <Button variant="ghost" size="sm" onClick={() => setAll(true)}>
          {t("Show more")}
        </Button>
      </Show>
    </section>
  );
}
