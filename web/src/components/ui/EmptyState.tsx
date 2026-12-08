import { type JSX, Show } from "solid-js";
import { useI18n } from "../../i18n";

/** What a list shows when there is nothing in it yet, or while it loads. */
export function EmptyState(props: {
  title: string;
  text?: string;
  loading?: boolean;
  action?: JSX.Element;
}) {
  const { t } = useI18n();
  return (
    <div class="mbl-empty" aria-busy={props.loading ? "true" : undefined}>
      <strong>{t(props.title)}</strong>
      <Show when={props.text}>
        <p>{t(props.text ?? "")}</p>
      </Show>
      <Show when={props.action}>{props.action}</Show>
    </div>
  );
}
