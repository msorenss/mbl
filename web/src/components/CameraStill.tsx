import { createSignal, onCleanup, Show } from "solid-js";
import { useI18n } from "../i18n";

/** A camera's latest picture, fetched anew a while after the last one came. */
export function CameraStill(props: {
  id: string;
  height: number;
  /** Milliseconds between pictures. */
  every: number;
  class?: string;
}) {
  const { t } = useI18n();
  const [turn, setTurn] = createSignal(0);
  const [failed, setFailed] = createSignal(false);
  let timer: number | undefined;
  const next = (wait: number) => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      // A page nobody looks at leaves the camera alone.
      if (document.hidden) next(wait);
      else setTurn((n) => n + 1);
    }, wait);
  };
  onCleanup(() => window.clearTimeout(timer));
  return (
    <>
      <img
        class={props.class}
        style={{ display: failed() ? "none" : undefined }}
        src={`/api/v1/cameras/${encodeURIComponent(props.id)}/still?height=${props.height}&n=${turn()}`}
        alt=""
        onLoad={() => {
          setFailed(false);
          next(props.every);
        }}
        onError={() => {
          setFailed(true);
          next(Math.max(props.every, 10_000));
        }}
      />
      <Show when={failed()}>
        <div class={`${props.class ?? ""} camera-missing`}>{t("No picture right now")}</div>
      </Show>
    </>
  );
}
