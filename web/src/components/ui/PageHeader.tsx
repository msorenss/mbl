import { type JSX, Show } from "solid-js";
import { useI18n } from "../../i18n";

/** The title row every page starts with: heading, one line of help, actions on the right. */
export function PageHeader(props: { title: string; intro?: string; actions?: JSX.Element }) {
  const { t } = useI18n();
  return (
    <header class="mbl-page-head">
      <div>
        <h1>{t(props.title)}</h1>
        <Show when={props.intro}>
          <p>{t(props.intro ?? "")}</p>
        </Show>
      </div>
      <Show when={props.actions}>
        <div class="mbl-actions">{props.actions}</div>
      </Show>
    </header>
  );
}
