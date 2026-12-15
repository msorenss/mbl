import { type JSX, Show } from "solid-js";

/** A step of the spacing scale: `--space-<n>` (1 = 4px, 2 = 8px … 8 = 32px). */
export type Space = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 8 | 10 | 12;

const space = (n: Space) => `var(--space-${n})`;

/** Children one under the other, `gap` apart. */
export function Stack(props: {
  gap?: Space;
  class?: string;
  style?: JSX.CSSProperties;
  children?: JSX.Element;
}) {
  return (
    <div
      class={props.class}
      style={{
        display: "flex",
        "flex-direction": "column",
        gap: space(props.gap ?? 4),
        ...props.style,
      }}
    >
      {props.children}
    </div>
  );
}

/** Children side by side, `gap` apart; `wrap` lets them flow onto more lines. */
export function Row(props: {
  gap?: Space;
  align?: JSX.CSSProperties["align-items"];
  justify?: JSX.CSSProperties["justify-content"];
  wrap?: boolean;
  class?: string;
  style?: JSX.CSSProperties;
  children?: JSX.Element;
}) {
  return (
    <div
      class={props.class}
      style={{
        display: "flex",
        gap: space(props.gap ?? 2),
        "align-items": props.align,
        "justify-content": props.justify,
        "flex-wrap": props.wrap ? "wrap" : undefined,
        ...props.style,
      }}
    >
      {props.children}
    </div>
  );
}

/** A labelled form field: the label, the control and an optional help line. */
export function Field(props: {
  label: JSX.Element;
  /** The control's id, so the label points at it. */
  for?: string;
  help?: JSX.Element;
  narrow?: boolean;
  children: JSX.Element;
}) {
  return (
    <div class="mbl-field" classList={{ "mbl-field-narrow": props.narrow }}>
      <label for={props.for}>{props.label}</label>
      {props.children}
      <Show when={props.help}>
        <p class="mbl-help">{props.help}</p>
      </Show>
    </div>
  );
}
