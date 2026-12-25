import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import { RATING_SOURCES, ratingName } from "../utils/ratings";
import { Badge, Button } from "./ui";

/** Server settings: the MDBList key for IMDb, Rotten Tomatoes, Metacritic ... ratings. */
export default function RatingsSettings() {
  const [hasKey, setHasKey] = createSignal(false);
  const [apiKey, setApiKey] = createSignal("");
  const [budget, setBudget] = createSignal(900);
  const [used, setUsed] = createSignal(0);
  const [paused, setPaused] = createSignal<number | null>(null);
  const [lastError, setLastError] = createSignal<string | null>(null);
  const [shown, setShown] = createSignal<string[]>([]);
  const [imdbEpisodes, setImdbEpisodes] = createSignal(false);
  const [imdbChecked, setImdbChecked] = createSignal<number | null>(null);
  const [imdbRated, setImdbRated] = createSignal<number | null>(null);
  const [imdbError, setImdbError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  type Settings = {
    hasMdblistKey: boolean;
    dailyBudget: number;
    usedToday: number;
    pausedUntil?: number | null;
    lastError?: string | null;
    displaySources: string[];
    imdbEpisodeRatings?: boolean;
    imdbEpisodesCheckedAt?: number | null;
    imdbEpisodesRated?: number | null;
    imdbEpisodesError?: string | null;
  };
  const apply = (data: Settings) => {
    setHasKey(data.hasMdblistKey);
    setBudget(data.dailyBudget);
    setUsed(data.usedToday);
    setPaused(data.pausedUntil ?? null);
    setLastError(data.lastError ?? null);
    setShown(data.displaySources);
    setImdbEpisodes(data.imdbEpisodeRatings ?? false);
    setImdbChecked(data.imdbEpisodesCheckedAt ?? null);
    setImdbRated(data.imdbEpisodesRated ?? null);
    setImdbError(data.imdbEpisodesError ?? null);
    setApiKey("");
  };

  onMount(async () => {
    try {
      const result = await client.GET("/api/v1/system/ratings");
      if (result.data) apply(result.data as Settings);
    } catch {
      setError("Could not load the rating settings.");
    }
  });

  const toggle = (source: string, on: boolean) => {
    const set = new Set(shown());
    if (on) set.add(source);
    else set.delete(source);
    setShown(RATING_SOURCES.filter((s) => set.has(s)));
  };

  const save = async (clear = false) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const result = await client.PUT("/api/v1/system/ratings", {
        body: {
          mdblistApiKey: apiKey().trim() || undefined,
          clearMdblistKey: clear,
          dailyBudget: budget(),
          displaySources: shown(),
          imdbEpisodeRatings: imdbEpisodes(),
        },
      });
      if (!result.data) {
        const message = (result.error as { message?: string } | undefined)?.message;
        throw new Error(
          message?.replace(/^[a-z_]+:\s*/, "") || "Could not save the rating settings.",
        );
      }
      apply(result.data as Settings);
      setNotice(clear ? "Removed." : "Saved.");
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save the rating settings.");
    } finally {
      setBusy(false);
    }
  };

  const test = async () => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const result = await client.POST("/api/v1/system/ratings/test");
      if (!result.data) {
        const message = (result.error as { message?: string } | undefined)?.message;
        throw new Error(message?.replace(/^[a-z_]+:\s*/, "") || "MDBList did not accept the key.");
      }
      const limit = result.data.dailyLimit;
      setNotice(
        limit ? `MDBList accepted the key (${limit} requests a day).` : "MDBList accepted the key.",
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : "MDBList did not accept the key.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="mbl-card-section">
      <h2>
        Ratings <Show when={hasKey()}>{<Badge>On</Badge>}</Show>
      </h2>
      <p style={{ color: "var(--text-secondary)" }}>
        With a free MDBList API key, title pages show ratings from IMDb, Rotten Tomatoes (critics
        and audience), Metacritic, Letterboxd, Trakt and TMDB. MBL fetches them in the background
        and asks again on a schedule. Create a key under Preferences on mdblist.com.
      </p>
      <div style={{ display: "grid", gap: "8px", "max-width": "420px" }}>
        <label>
          MDBList API key
          <input
            type="password"
            value={apiKey()}
            placeholder={hasKey() ? "Saved; enter a new key to replace it" : ""}
            onInput={(e) => setApiKey(e.currentTarget.value)}
            autocomplete="off"
            style={{ width: "100%" }}
          />
        </label>
        <label>
          Requests per day
          <input
            type="number"
            min="1"
            max="100000"
            value={budget()}
            onInput={(e) => setBudget(Number(e.currentTarget.value) || 1)}
            style={{ width: "100%" }}
          />
        </label>
        <Show when={hasKey()}>
          <p style={{ margin: 0, color: "var(--text-secondary)" }}>
            {`Used today: ${used()} of ${budget()}`}
          </p>
        </Show>
        <Show when={paused()}>
          {(until) => (
            <p style={{ margin: 0, color: "var(--warning-text)" }}>
              {`Paused until ${new Date(until()).toLocaleString()}: MDBList's daily limit is used up.`}
            </p>
          )}
        </Show>
        <Show when={lastError() && !paused()}>
          <p style={{ margin: 0, color: "var(--danger-text)" }}>{lastError()}</p>
        </Show>
      </div>
      <fieldset style={{ border: "none", padding: 0, margin: "12px 0 0" }}>
        <legend style={{ "font-weight": "600", "margin-bottom": "6px" }}>
          Shown on title pages
        </legend>
        <div style={{ display: "flex", "flex-wrap": "wrap", gap: "6px 16px" }}>
          <For each={RATING_SOURCES}>
            {(source) => (
              <label style={{ display: "flex", gap: "6px", "align-items": "center" }}>
                <input
                  type="checkbox"
                  checked={shown().includes(source)}
                  onChange={(e) => toggle(source, e.currentTarget.checked)}
                />
                {ratingName(source)}
              </label>
            )}
          </For>
        </div>
      </fieldset>
      <fieldset style={{ border: "none", padding: 0, margin: "12px 0 0" }}>
        <legend style={{ "font-weight": "600", "margin-bottom": "6px" }}>Episodes</legend>
        <label style={{ display: "flex", gap: "6px", "align-items": "center" }}>
          <input
            type="checkbox"
            class="mbl-switch"
            checked={imdbEpisodes()}
            onChange={(e) => setImdbEpisodes(e.currentTarget.checked)}
          />
          IMDb ratings for episodes
        </label>
        <p style={{ margin: "4px 0 0", color: "var(--text-secondary)" }}>
          Once a week MBL reads IMDb's public datasets (about 60 MB) and keeps the ratings of the
          episodes you have. IMDb allows the datasets for personal, non-commercial use only. Shows
          need an IMDb id.
        </p>
        <Show when={imdbEpisodes() && imdbChecked()}>
          {(at) => (
            <p style={{ margin: "4px 0 0", color: "var(--text-secondary)" }}>
              {`Last read ${new Date(at()).toLocaleString()}: ${imdbRated() ?? 0} episodes rated.`}
            </p>
          )}
        </Show>
        <Show when={imdbEpisodes() && imdbError()}>
          <p style={{ margin: "4px 0 0", color: "var(--danger-text)" }}>{imdbError()}</p>
        </Show>
      </fieldset>
      <div style={{ display: "flex", gap: "8px", "margin-top": "12px", "flex-wrap": "wrap" }}>
        <Button onClick={() => void save()} disabled={busy()}>
          Save
        </Button>
        <Button variant="secondary" onClick={() => void test()} disabled={busy() || !hasKey()}>
          Test connection
        </Button>
        <Show when={hasKey()}>
          <Button variant="secondary" onClick={() => void save(true)} disabled={busy()}>
            Remove
          </Button>
        </Show>
      </div>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger-text)" }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ color: "var(--success-text)" }}>
          {notice()}
        </p>
      </Show>
    </section>
  );
}
