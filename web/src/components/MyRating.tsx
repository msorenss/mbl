import { createSignal, For, Show } from "solid-js";
import client from "../api/client";

/** Your own rating of a title: five stars in half steps (1–10). Private to you. */
export default function MyRating(props: { itemId: number; rating?: number | null }) {
  const [rating, setRating] = createSignal<number | null>(props.rating ?? null);
  const [hover, setHover] = createSignal<number | null>(null);
  const [error, setError] = createSignal("");
  const shown = () => hover() ?? rating() ?? 0;

  const save = async (value: number | null) => {
    setError("");
    const before = rating();
    setRating(value);
    const result = await client.PUT("/api/v1/items/{id}/my-rating", {
      params: { path: { id: props.itemId } },
      body: { rating: value },
    });
    if (!result.response.ok) {
      setRating(before);
      setError("Could not save your rating.");
    }
  };

  return (
    <div style={{ display: "flex", "align-items": "center", gap: "10px", "flex-wrap": "wrap" }}>
      <span style={{ "font-size": "var(--font-size-sm)", color: "var(--text-secondary)" }}>
        Your rating
      </span>
      <fieldset
        aria-label="Your rating"
        style={{ display: "flex", border: "none", margin: 0, padding: 0 }}
        onMouseLeave={() => setHover(null)}
      >
        <For each={[1, 2, 3, 4, 5]}>
          {(star) => (
            <span style={{ position: "relative", display: "inline-block", width: "24px" }}>
              <span
                aria-hidden="true"
                style={{
                  "font-size": "22px",
                  color: "var(--border)",
                  "line-height": "1",
                }}
              >
                ★
              </span>
              <span
                aria-hidden="true"
                style={{
                  position: "absolute",
                  left: 0,
                  top: 0,
                  overflow: "hidden",
                  width: shown() >= star * 2 ? "100%" : shown() === star * 2 - 1 ? "50%" : "0%",
                  "font-size": "22px",
                  color: "var(--accent-text)",
                  "line-height": "1",
                }}
              >
                ★
              </span>
              <For each={[star * 2 - 1, star * 2]}>
                {(value) => (
                  <input
                    type="radio"
                    name={`my-rating-${props.itemId}`}
                    value={value}
                    checked={rating() === value}
                    aria-label={`${value} of 10`}
                    title={`${value} of 10`}
                    onMouseEnter={() => setHover(value)}
                    onFocus={() => setHover(value)}
                    onBlur={() => setHover(null)}
                    onChange={() => void save(value)}
                    style={{
                      position: "absolute",
                      top: 0,
                      left: value % 2 === 1 ? "0" : "50%",
                      width: "50%",
                      height: "100%",
                      margin: 0,
                      opacity: 0,
                      cursor: "pointer",
                    }}
                  />
                )}
              </For>
            </span>
          )}
        </For>
      </fieldset>
      <Show when={rating()}>
        {(value) => (
          <>
            <span style={{ "font-weight": "600" }}>{`${value()}/10`}</span>
            <button
              type="button"
              onClick={() => void save(null)}
              style={{
                background: "transparent",
                border: "none",
                color: "var(--text-secondary)",
                cursor: "pointer",
                "font-size": "12px",
              }}
            >
              Remove
            </button>
          </>
        )}
      </Show>
      <Show when={error()}>
        <span role="alert" style={{ color: "var(--danger-text)", "font-size": "12px" }}>
          {error()}
        </span>
      </Show>
    </div>
  );
}
