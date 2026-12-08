import type { JSX } from "solid-js";

export type StatusTone = "neutral" | "ok" | "accent" | "warn" | "danger";

/** A small rounded label for a state: online, busy, paused, failed. */
export function StatusPill(props: { tone?: StatusTone; children: JSX.Element; title?: string }) {
  return (
    <span class="mbl-pill" data-tone={props.tone ?? "neutral"} title={props.title}>
      {props.children}
    </span>
  );
}
