import { createSignal, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { Badge, Button, Field, Row, Stack } from "./ui";

type Settings = components["schemas"]["SpotifySettings"];

export const SPOTIFY_DASHBOARD_URL = "https://developer.spotify.com/dashboard";

/** Server settings: the household's Spotify app, so people can bring their playlists. */
export default function SpotifySettings() {
  const [settings, setSettings] = createSignal<Settings>();
  const [clientId, setClientId] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const show = (data: Settings) => {
    setSettings(data);
    setClientId(data.clientId);
  };
  onMount(async () => {
    const res = await client.GET("/api/v1/system/spotify").catch(() => undefined);
    if (res?.data) show(res.data);
    else setError("Could not load Spotify settings.");
  });
  const save = async (id: string, browserPlayer?: boolean) => {
    setBusy(true);
    setError("");
    setNotice("");
    const res = await client
      .PUT("/api/v1/system/spotify", { body: { clientId: id.trim(), browserPlayer } })
      .catch(() => undefined);
    setBusy(false);
    if (!res?.data) {
      setError(apiErrorMessage(res?.error, "Could not save the Spotify settings."));
      return;
    }
    show(res.data);
    setNotice(id ? "Saved." : "Removed.");
  };

  return (
    <section class="mbl-card-section">
      <Stack gap={3}>
        <h2 style={{ margin: 0 }}>
          <span translate="no">Spotify</span>{" "}
          <Badge variant={settings()?.clientId ? "success" : "default"}>
            {settings()?.clientId ? "On" : "Off"}
          </Badge>
        </h2>
        <p style={{ margin: 0, color: "var(--text-secondary)" }}>
          People connect their own Spotify account to make playlists and karaoke lists of the songs
          MBL has, and to control what Spotify plays.
        </p>
        <Show when={settings()}>
          {(s) => (
            <>
              <p style={{ margin: 0, color: "var(--text-secondary)" }}>
                Make an app on Spotify's developer page (its owner needs Premium), choose Web API,
                add the redirect URI below, and add each person under User Management (five at
                most).{" "}
                <a
                  translate="no"
                  href={SPOTIFY_DASHBOARD_URL}
                  target="_blank"
                  rel="noopener noreferrer"
                  style={{ color: "var(--accent-text)", "text-decoration": "underline" }}
                >
                  developer.spotify.com
                </a>
              </p>
              <Field label="Redirect URI">
                <code class="mbl-code" style={{ "overflow-wrap": "anywhere" }}>
                  {s().redirectUri}
                </code>
              </Field>
              <Show when={!s().addressOk}>
                <p role="alert" style={{ margin: 0 }}>
                  Spotify refuses this address because it is not https. Set up a certificate under
                  Network and open MBL over https.
                </p>
              </Show>
              <form
                class="mbl-stack"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!busy() && clientId().trim()) void save(clientId());
                }}
              >
                <Field
                  label="Client ID"
                  for="spotify-client-id"
                  help="Changing it disconnects everyone."
                >
                  <input
                    id="spotify-client-id"
                    value={clientId()}
                    onInput={(e) => setClientId(e.currentTarget.value)}
                    autocomplete="off"
                    spellcheck={false}
                  />
                </Field>
                <Row gap={2} wrap>
                  <Button type="submit" disabled={busy() || !clientId().trim()}>
                    Save
                  </Button>
                  <Show when={s().clientId}>
                    <Button
                      type="button"
                      variant="secondary"
                      disabled={busy()}
                      onClick={() => void save("")}
                    >
                      Remove
                    </Button>
                  </Show>
                </Row>
              </form>
              <Show when={s().clientId}>
                <Stack gap={1}>
                  <label style={{ display: "flex", gap: "10px", "align-items": "center" }}>
                    <input
                      type="checkbox"
                      class="mbl-switch"
                      checked={s().browserPlayer}
                      disabled={busy()}
                      onChange={(e) => {
                        const box = e.currentTarget;
                        void save(s().clientId, box.checked).then(() => {
                          // What the server says, also when it could not be saved.
                          box.checked = s().browserPlayer;
                        });
                      }}
                    />
                    <span>Let people play Spotify in the browser</span>
                  </label>
                  <small style={{ color: "var(--text-muted)" }}>
                    Spotify's own program then runs inside MBL's page, where it could also reach the
                    person's sign-in to MBL. It is loaded only when someone presses Play in this
                    browser. People connect Spotify once more, and it needs Premium.
                  </small>
                </Stack>
              </Show>
            </>
          )}
        </Show>
        <Show when={error()}>
          <p role="alert" style={{ margin: 0 }}>
            {error()}
          </p>
        </Show>
        <Show when={notice()}>
          <p role="status" style={{ margin: 0 }}>
            {notice()}
          </p>
        </Show>
      </Stack>
    </section>
  );
}
