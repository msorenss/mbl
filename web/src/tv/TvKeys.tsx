import { For, Show } from "solid-js";
import { useI18n } from "../i18n";

const KEYS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"];

/** On-screen letters for remotes without a keyboard, with a search button when there is one. */
export function TvKeys(props: {
  value: string;
  onChange: (value: string) => void;
  onSearch?: () => void;
}) {
  const { t } = useI18n();
  const wide = (key: string, label: () => string, press: () => void) => (
    <button
      type="button"
      class="tv-key wide"
      data-tv-focus
      data-tv-key={`key-${key}`}
      onClick={press}
    >
      {label()}
    </button>
  );
  return (
    <div class="tv-keys">
      <For each={KEYS}>
        {(k) => (
          <button
            type="button"
            class="tv-key"
            data-tv-focus
            data-tv-key={`key-${k}`}
            onClick={() => props.onChange(props.value + k.toLowerCase())}
          >
            {k}
          </button>
        )}
      </For>
      {wide(
        "space",
        () => t("Space"),
        () => props.onChange(`${props.value} `),
      )}
      {wide(
        "back",
        () => "⌫",
        () => props.onChange(props.value.slice(0, -1)),
      )}
      {wide(
        "clear",
        () => t("Clear"),
        () => props.onChange(""),
      )}
      <Show when={props.onSearch}>
        {wide(
          "search",
          () => `🔍 ${t("search")}`,
          () => props.onSearch?.(),
        )}
      </Show>
    </div>
  );
}
