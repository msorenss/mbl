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

export const USDB_REGISTER_URL = "https://usdb.animux.de/index.php?link=register";

/** The admin's own USDB account, used to fetch UltraStar karaoke files on a track's page. */
export default function UsdbSettings() {
  const [user, setUser] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [passwordSet, setPasswordSet] = createSignal(false);
  const [configured, setConfigured] = createSignal(false);
  const [automatic, setAutomatic] = createSignal(false);
  const [loaded, setLoaded] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  type Settings = { configured: boolean; user: string; password: string; automatic: boolean };
  const show = (data: Settings) => {
    setUser(data.user);
    setPassword("");
    setPasswordSet(data.password !== "");
    setConfigured(data.configured);
    setAutomatic(data.automatic);
    setLoaded(true);
  };

  onMount(async () => {
    const result = await client.GET("/api/v1/system/usdb");
    if (!result.data) {
      setError("Could not load the USDB settings.");
      return;
    }
    show(result.data);
  });

  const store = async (
    body: { user: string; password?: string; automatic?: boolean },
    done: string,
  ) => {
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.PUT("/api/v1/system/usdb", { body });
    setBusy(false);
    if (!result.data) {
      setError(apiErrorMessage(result.error, "Could not save the USDB settings."));
      return false;
    }
    show(result.data);
    setNotice(done);
    return true;
  };

  const save = async (e: Event) => {
    e.preventDefault();
    await store(
      { user: user(), password: password() || undefined, automatic: automatic() },
      "Saved.",
    );
  };

  const test = async () => {
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.POST("/api/v1/system/usdb/test");
    setBusy(false);
    if (!result.data) {
      setError(apiErrorMessage(result.error, "Could not sign in to USDB."));
      return;
    }
    setNotice(`Signed in to USDB as ${result.data.user}.`);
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
        <h2 style={{ margin: 0, "font-size": "18px", "font-weight": "700" }}>
          Karaoke files from USDB
        </h2>
        <Badge variant={configured() ? "success" : "default"}>{configured() ? "On" : "Off"}</Badge>
      </div>
      <p
        style={{
          "font-size": "13px",
          color: "var(--text-secondary)",
          "line-height": "1.6",
          "margin-bottom": "16px",
        }}
      >
        USDB is the UltraStar community's collection of karaoke files (notes and lyrics, no music).
        With your own free account, an admin can find a file on a track's page and MBL saves it next
        to the song.{" "}
        <a href={USDB_REGISTER_URL} target="_blank" rel="noopener noreferrer">
          Create an account on USDB
        </a>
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
          <label style={{ display: "grid", gap: "6px", "font-size": "13px" }}>
            <span>USDB user name</span>
            <input
              type="text"
              autocomplete="off"
              value={user()}
              onInput={(e) => setUser(e.currentTarget.value)}
              style={fieldStyle}
            />
          </label>
          <label style={{ display: "grid", gap: "6px", "font-size": "13px" }}>
            <span>USDB password</span>
            <input
              type="password"
              autocomplete="new-password"
              value={password()}
              placeholder={passwordSet() ? "Saved (leave empty to keep)" : ""}
              onInput={(e) => setPassword(e.currentTarget.value)}
              style={fieldStyle}
            />
          </label>
          <div style={{ display: "grid", gap: "6px" }}>
            <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
              <input
                type="checkbox"
                class="mbl-switch"
                checked={automatic()}
                onChange={(e) => setAutomatic(e.currentTarget.checked)}
              />
              <span style={{ "font-size": "14px", "font-weight": "600" }}>
                Always use USDB's karaoke file when there is one
              </span>
            </label>
            <p
              style={{
                margin: 0,
                "font-size": "13px",
                color: "var(--text-secondary)",
                "line-height": "1.6",
              }}
            >
              When someone opens a song or a YouTube video without a karaoke file, in any app, MBL
              looks for it on USDB by artist, title and length. Files you have added yourself always
              come first. The first time can take a few seconds.
            </p>
          </div>
          <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
            <Button type="submit" variant="primary" size="md" disabled={busy()}>
              {busy() ? "Saving…" : "Save"}
            </Button>
            <Button
              type="button"
              variant="secondary"
              size="md"
              disabled={busy() || !configured()}
              onClick={test}
            >
              Test sign-in
            </Button>
            <Button
              type="button"
              variant="secondary"
              size="md"
              disabled={busy() || !configured()}
              onClick={() => void store({ user: "" }, "USDB account removed.")}
            >
              Remove account
            </Button>
          </div>
        </form>
      </Show>
    </div>
  );
}
