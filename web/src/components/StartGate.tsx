import { type JSX, Show } from "solid-js";
import { useStartPage } from "../utils/startPage";

/**
 * Chooses the page to open on before the shell is built. It must stay outside the shell, which
 * animates page changes: the browser holds those back in a tab that is not being drawn, so MBL
 * opened in the background would stay on Home.
 */
export function StartGate(props: { tv?: boolean; children: JSX.Element }) {
  const ready = props.tv
    ? useStartPage("/tv", (page) =>
        ["/karaoke", "/webtv", "/cameras", "/search"].includes(page) ? `/tv${page}` : undefined,
      )
    : useStartPage("/", (page) => page);
  return <Show when={ready()}>{props.children}</Show>;
}
