import type { components } from "../api/schema";
import { webUrl } from "./webUrl";

/** The video a page's `?play=<address>&title=<name>` asks for, as the player's source. */
export function videoSource(
  play: unknown,
  name: unknown,
): components["schemas"]["OnlineSource"] | undefined {
  const url = typeof play === "string" ? webUrl(play) : undefined;
  if (!url) return undefined;
  const title = typeof name === "string" ? name.trim() : "";
  return {
    id: url,
    url,
    title: title || url,
    kind: "page",
    availability: "unchecked",
    detail: "",
    episodes: [],
  };
}
