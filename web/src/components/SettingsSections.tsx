import { createSignal, For, type JSX, Show } from "solid-js";
import { useI18n } from "../i18n";
import { AppIcon, type AppIconName } from "./ui/AppIcon";

export interface SettingsSection {
  /** Stable id, kept in `?section=` so a link or a reload opens the same group. */
  id: string;
  label: string;
  icon: AppIconName;
  /** One line under the heading saying what is in the group. */
  description?: string;
  content: () => JSX.Element;
}

const readSection = (ids: string[]): string => {
  if (typeof window === "undefined") return ids[0];
  const wanted = new URLSearchParams(window.location.search).get("section");
  return wanted && ids.includes(wanted) ? wanted : ids[0];
};

/**
 * A settings page split into groups: a menu on the left (chips on narrow screens) and the
 * chosen group's cards on the right. The group is kept in the address so it survives a
 * reload and can be linked to.
 */
export default function SettingsSections(props: {
  title: string;
  intro?: string;
  label: string;
  sections: SettingsSection[];
}) {
  const { t } = useI18n();
  const [active, setActive] = createSignal(readSection(props.sections.map((s) => s.id)));
  const current = () => props.sections.find((s) => s.id === active()) ?? props.sections[0];

  const choose = (id: string) => {
    setActive(id);
    const url = new URL(window.location.href);
    if (id === props.sections[0]?.id) url.searchParams.delete("section");
    else url.searchParams.set("section", id);
    window.history.replaceState(window.history.state, "", url);
    window.scrollTo({ top: 0 });
  };

  return (
    <div class="mbl-settings">
      <header class="mbl-settings-head">
        <h1>{t(props.title)}</h1>
        <Show when={props.intro}>
          <p>{t(props.intro ?? "")}</p>
        </Show>
      </header>
      <nav class="mbl-settings-nav" aria-label={t(props.label)}>
        <For each={props.sections}>
          {(section) => (
            <button
              type="button"
              aria-current={active() === section.id ? "true" : undefined}
              onClick={() => choose(section.id)}
            >
              <AppIcon name={section.icon} size={18} />
              <span>{t(section.label)}</span>
            </button>
          )}
        </For>
      </nav>
      <div class="mbl-settings-body">
        <Show when={current()} keyed>
          {(section) => (
            <>
              <div class="mbl-settings-section-head">
                <h2>{t(section.label)}</h2>
                <Show when={section.description}>
                  <p>{t(section.description ?? "")}</p>
                </Show>
              </div>
              {section.content()}
            </>
          )}
        </Show>
      </div>
    </div>
  );
}
