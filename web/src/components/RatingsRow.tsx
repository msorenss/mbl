import { For, Show } from "solid-js";
import { formatRating, ratingName, type SourceRating, safeRatingUrl } from "../utils/ratings";

/** Ratings from IMDb, Rotten Tomatoes, Metacritic, ... under the title; each links to its page. */
export default function RatingsRow(props: { ratings: SourceRating[] }) {
  return (
    <Show when={props.ratings.length > 0}>
      <ul
        class="mbl-ratings-row"
        aria-label="Ratings"
        style={{
          display: "flex",
          "flex-wrap": "wrap",
          gap: "6px 14px",
          margin: "0 0 var(--space-3)",
          padding: "0",
          "list-style": "none",
          "font-size": "var(--font-size-sm)",
          color: "var(--text-secondary)",
        }}
      >
        <For each={props.ratings}>
          {(r) => {
            const url = safeRatingUrl(r.url);
            const votes = r.votes ? `${r.votes.toLocaleString()} votes` : undefined;
            const body = (
              <>
                <span>{ratingName(r.source)}</span>{" "}
                <strong style={{ color: "var(--text-primary)" }}>{formatRating(r)}</strong>
              </>
            );
            return (
              <li title={votes}>
                <Show when={url} fallback={body}>
                  <a
                    href={url}
                    target="_blank"
                    rel="noopener noreferrer"
                    style={{ color: "inherit", "text-decoration": "none" }}
                  >
                    {body}
                  </a>
                </Show>
              </li>
            );
          }}
        </For>
      </ul>
    </Show>
  );
}
