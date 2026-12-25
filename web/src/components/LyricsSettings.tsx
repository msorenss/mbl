import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import { Badge, Button } from "./ui";

const fieldStyle = {
  width: "100%",
  padding: "8px 10px",
  "border-radius": "var(--radius-md)",
  border: "1px solid var(--border)",
  background: "var(--bg-base)",
  color: "var(--text-primary)",
  "font-size": "14px",
};

/** Admin switch for song lyrics from Karalyr and LRCLIB when a track has none of its own. */
export default function LyricsSettings() {
  const [enabled, setEnabled] = createSignal(false);
  const [karalyrUrl, setKaralyrUrl] = createSignal("");
  const [lrclibUrl, setLrclibUrl] = createSignal("");
  const [cached, setCached] = createSignal(0);
  const [misses, setMisses] = createSignal(0);
  const [loaded, setLoaded] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  type Settings = {
    enabled: boolean;
    karalyrUrl: string;
    lrclibUrl: string;
    cachedTracks: number;
    cacheMisses: number;
  };
  const show = (data: Settings) => {
    setEnabled(data.enabled);
    setKaralyrUrl(data.karalyrUrl);
    setLrclibUrl(data.lrclibUrl);
    setCached(data.cachedTracks);
    setMisses(data.cacheMisses);
    setLoaded(true);
  };

  onMount(async () => {
    const result = await client.GET("/api/v1/system/lyrics");
    if (!result.data) {
      setError("Could not load the lyrics settings.");
      return;
    }
    show(result.data);
  });

  const save = async (e: Event) => {
    e.preventDefault();
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.PUT("/api/v1/system/lyrics", {
      body: { enabled: enabled(), karalyrUrl: karalyrUrl(), lrclibUrl: lrclibUrl() },
    });
    setBusy(false);
    if (!result.data) {
      setError(apiErrorMessage(result.error, "Could not save the lyrics settings."));
      return;
    }
    show(result.data);
    setNotice("Saved.");
  };

  const clear = async () => {
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.DELETE("/api/v1/system/lyrics/cache");
    setBusy(false);
    if (!result.data) {
      setError("Could not clear the saved lyrics.");
      return;
    }
    show(result.data);
    setNotice("Saved lyrics cleared.");
  };

  return (
    <div
      style={{
        background: "var(--bg-surface)",
        border: "1px solid var(--border)",
        "border-radius": "var(--radius-lg)",
        padding: "24px",
        "margin-bottom": "24px",
      }}
    >
      <div
        style={{ display: "flex", "align-items": "center", gap: "10px", "margin-bottom": "12px" }}
      >
        <h2 style={{ margin: 0, "font-size": "18px", "font-weight": "700" }}>Lyrics online</h2>
        <Badge variant={enabled() ? "success" : "default"}>{enabled() ? "On" : "Off"}</Badge>
      </div>
      <p
        style={{
          "font-size": "13px",
          color: "var(--text-secondary)",
          "line-height": "1.6",
          "margin-bottom": "16px",
        }}
      >
        When a track has no lyrics file or tag, MBL looks them up by artist, title and length: first
        Karalyr (word by word, for karaoke), then LRCLIB. Each track is looked up once; tracks
        without a match are tried again after a week.
      </p>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger-text)", margin: "0 0 12px" }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ margin: "0 0 12px" }}>
          {notice()}
        </p>
      </Show>
      <Show when={loaded()}>
        <form onSubmit={save} style={{ display: "grid", gap: "16px" }}>
          <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
            <input
              type="checkbox"
              class="mbl-switch"
              checked={enabled()}
              onChange={(e) => setEnabled(e.currentTarget.checked)}
            />
            <span style={{ "font-size": "14px", "font-weight": "600" }}>Look up lyrics online</span>
          </label>
          <label style={{ display: "grid", gap: "6px", "font-size": "13px" }}>
            <span>Karalyr address (empty: not used)</span>
            <input
              type="url"
              value={karalyrUrl()}
              placeholder="https://karalyr.com"
              onInput={(e) => setKaralyrUrl(e.currentTarget.value)}
              style={fieldStyle}
            />
          </label>
          <label style={{ display: "grid", gap: "6px", "font-size": "13px" }}>
            <span>LRCLIB address (empty: not used)</span>
            <input
              type="url"
              value={lrclibUrl()}
              placeholder="https://lrclib.net"
              onInput={(e) => setLrclibUrl(e.currentTarget.value)}
              style={fieldStyle}
            />
          </label>
          <p style={{ margin: 0, "font-size": "13px", color: "var(--text-secondary)" }}>
            {`Saved: ${cached()} tracks with lyrics, ${misses()} without.`}
          </p>
          <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
            <Button type="submit" variant="primary" size="md" disabled={busy()}>
              {busy() ? "Saving…" : "Save"}
            </Button>
            <Button
              type="button"
              variant="secondary"
              size="md"
              disabled={busy() || cached() + misses() === 0}
              onClick={clear}
            >
              Clear saved lyrics
            </Button>
          </div>
        </form>
      </Show>
    </div>
  );
}
