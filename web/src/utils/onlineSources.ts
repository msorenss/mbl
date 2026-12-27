import type { components } from "../api/schema";
import { webUrl } from "./webUrl";

type Source = components["schemas"]["OnlineSource"];

/**
 * What MBL can try to play, the ones it knows it can first: a page that needs a sign-in or is gone
 * only opens in a browser.
 */
export function playableSources(found: { results: Source[]; indexed: Source[] }): Source[] {
  const seen = new Set<string>();
  const all = [...found.results, ...found.indexed].filter((s) => {
    if (s.availability === "restricted" || s.availability === "unavailable") return false;
    if (!webUrl(s.url) || seen.has(s.url)) return false;
    seen.add(s.url);
    return true;
  });
  return [...all.filter((s) => s.canPlay), ...all.filter((s) => !s.canPlay)];
}
