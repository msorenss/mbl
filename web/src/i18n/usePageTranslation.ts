import { createEffect, onCleanup, onMount } from "solid-js";
import { localizeDomSubtree, useI18n } from "./index";

/** Keeps the page's texts in the chosen language, also as they change; call once per page. */
export function usePageTranslation(path?: () => string): void {
  const { locale } = useI18n();

  onMount(() => {
    if (typeof MutationObserver === "undefined") return;
    let scheduled = false;
    let isLocalizing = false;
    const observer = new MutationObserver(() => {
      if (isLocalizing || scheduled) return;
      scheduled = true;
      queueMicrotask(() => {
        scheduled = false;
        isLocalizing = true;
        try {
          localizeDomSubtree(document.body, locale());
        } finally {
          isLocalizing = false;
        }
      });
    });
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["placeholder", "title", "aria-label"],
    });
    onCleanup(() => observer.disconnect());
  });

  createEffect(() => {
    const current = locale();
    path?.();
    if (typeof document !== "undefined" && document.body) {
      queueMicrotask(() => localizeDomSubtree(document.body, current));
    }
  });
}
