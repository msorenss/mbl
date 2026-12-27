import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { refreshCameraAccess } from "../utils/cameras";
import { Badge, Button, Row } from "./ui";

type Report = components["schemas"]["CameraConnectionReport"];
type Account = { id: number; username: string; isAdmin: boolean };

/** Frigate's address and sign-in, and the accounts that may see its cameras. */
export default function CameraSettings() {
  const { t } = useI18n();
  const [enabled, setEnabled] = createSignal(false);
  const [active, setActive] = createSignal(false);
  const [url, setUrl] = createSignal("");
  const [user, setUser] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [hasPassword, setHasPassword] = createSignal(false);
  const [streamUrl, setStreamUrl] = createSignal("");
  const [streamUser, setStreamUser] = createSignal("");
  const [streamPassword, setStreamPassword] = createSignal("");
  const [hasStreamPassword, setHasStreamPassword] = createSignal(false);
  const [selfSigned, setSelfSigned] = createSignal(false);
  const [viewers, setViewers] = createSignal<number[]>([]);
  const [accounts, setAccounts] = createSignal<Account[]>([]);
  const [report, setReport] = createSignal<Report>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  // Saving before the stored settings have come would clear them.
  const [loaded, setLoaded] = createSignal(false);

  onMount(async () => {
    const [settings, users] = await Promise.all([
      client.GET("/api/v1/cameras/settings").catch(() => undefined),
      client.GET("/api/v1/users").catch(() => undefined),
    ]);
    if (users?.data) setAccounts(users.data.filter((account) => !account.isAdmin));
    if (!settings?.data || !users?.data) {
      setError(t("Could not load the camera settings."));
      return;
    }
    const s = settings.data;
    setEnabled(s.enabled);
    setActive(s.enabled);
    setUrl(s.url);
    setUser(s.user);
    setHasPassword(s.hasPassword);
    setStreamUrl(s.streamUrl);
    setStreamUser(s.streamUser);
    setHasStreamPassword(s.hasStreamPassword);
    setSelfSigned(s.allowSelfSigned);
    setViewers(s.viewers);
    setLoaded(true);
  });

  const connection = () => ({
    url: url().trim(),
    user: user().trim(),
    password: password() || undefined,
    streamUrl: streamUrl().trim(),
    streamUser: streamUser().trim(),
    streamPassword: streamPassword() || undefined,
    allowSelfSigned: selfSigned(),
  });
  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError("");
    setNotice("");
    setReport(undefined);
    try {
      await action();
    } catch {
      setError(t("Could not reach the server."));
    } finally {
      setBusy(false);
    }
  };
  const test = () =>
    run(async () => {
      const answer = await client.POST("/api/v1/cameras/test", { body: connection() });
      if (answer.data) setReport(answer.data);
      else setError(apiErrorMessage(answer.error, t("The camera does not answer.")));
    });
  const save = () =>
    run(async () => {
      const answer = await client.PUT("/api/v1/cameras/settings", {
        body: { ...connection(), enabled: enabled(), viewers: viewers() },
      });
      if (!answer.data) {
        setError(apiErrorMessage(answer.error, t("Could not save settings.")));
        return;
      }
      setPassword("");
      setHasPassword(answer.data.hasPassword);
      setStreamPassword("");
      setHasStreamPassword(answer.data.hasStreamPassword);
      setActive(answer.data.enabled);
      setViewers(answer.data.viewers);
      refreshCameraAccess();
      setNotice(t("Saved."));
    });
  const toggle = (id: number, on: boolean) =>
    setViewers((list) => (on ? [...list, id] : list.filter((other) => other !== id)));

  return (
    <section
      class="mbl-card-section"
      style={{ display: "grid", gap: "14px" }}
      aria-label={t("Cameras")}
    >
      <Row gap={2} align="center">
        <h2 style={{ margin: 0 }}>{t("Cameras (Frigate)")}</h2>
        <Badge variant={active() ? "success" : "default"}>{active() ? t("On") : t("Off")}</Badge>
      </Row>
      <p style={{ margin: 0 }}>
        {t(
          "Shows the cameras from Frigate in MBL. Make an account in Frigate that may only look, and use it here. MBL changes nothing in Frigate.",
        )}
      </p>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0, color: "var(--danger-text)" }}>
          {error()}
        </p>
      </Show>
      <div class="mbl-field">
        <label for="camera-url">{t("Frigate's address")}</label>
        <input
          id="camera-url"
          type="url"
          value={url()}
          placeholder="http://192.168.1.10:8971"
          onInput={(e) => setUrl(e.currentTarget.value)}
        />
      </div>
      <div class="mbl-field">
        <label for="camera-user">{t("User name in Frigate")}</label>
        <input
          id="camera-user"
          value={user()}
          autocomplete="off"
          onInput={(e) => setUser(e.currentTarget.value)}
        />
      </div>
      <Show when={user().trim()}>
        <div class="mbl-field">
          <label for="camera-password">{t("Password in Frigate")}</label>
          <input
            id="camera-password"
            type="password"
            value={password()}
            autocomplete="new-password"
            placeholder={hasPassword() ? t("Saved. Leave empty to keep it.") : ""}
            onInput={(e) => setPassword(e.currentTarget.value)}
          />
        </div>
      </Show>
      <div class="mbl-field">
        <label for="camera-streams">{t("Address of the live streams (optional)")}</label>
        <input
          id="camera-streams"
          value={streamUrl()}
          placeholder="rtsp://192.168.1.10:8554"
          onInput={(e) => setStreamUrl(e.currentTarget.value)}
        />
      </div>
      <div class="mbl-field">
        <label for="camera-stream-user">{t("User name for the live streams (optional)")}</label>
        <input
          id="camera-stream-user"
          value={streamUser()}
          autocomplete="off"
          onInput={(e) => setStreamUser(e.currentTarget.value)}
        />
      </div>
      <Show when={streamUser().trim()}>
        <div class="mbl-field">
          <label for="camera-stream-password">{t("Password for the live streams")}</label>
          <input
            id="camera-stream-password"
            type="password"
            value={streamPassword()}
            autocomplete="new-password"
            placeholder={hasStreamPassword() ? t("Saved. Leave empty to keep it.") : ""}
            onInput={(e) => setStreamPassword(e.currentTarget.value)}
          />
        </div>
      </Show>
      <Show when={url().trim().startsWith("https:")}>
        <label>
          <input
            type="checkbox"
            checked={selfSigned()}
            onChange={(e) => setSelfSigned(e.currentTarget.checked)}
          />{" "}
          {t("Accept a certificate that Frigate made itself")}
        </label>
      </Show>
      <fieldset style={{ border: "0", margin: 0, padding: 0, display: "grid", gap: "8px" }}>
        <legend>{t("Who may see the cameras")}</legend>
        <p style={{ margin: 0 }}>{t("Administrators always may.")}</p>
        <For each={accounts()}>
          {(account) => (
            <label>
              <input
                type="checkbox"
                checked={viewers().includes(account.id)}
                onChange={(e) => toggle(account.id, e.currentTarget.checked)}
              />{" "}
              {account.username}
            </label>
          )}
        </For>
      </fieldset>
      <label>
        <input
          type="checkbox"
          checked={enabled()}
          onChange={(e) => setEnabled(e.currentTarget.checked)}
        />{" "}
        {t("Show the cameras in MBL")}
      </label>
      <Show when={report()}>
        {(found) => (
          <div role="status">
            <p style={{ margin: 0 }}>
              {t("Connected to Frigate")} {found().version}:{" "}
              {found()
                .cameras.map((camera) => camera.name)
                .join(", ")}
            </p>
            <Show when={!found().liveReachable}>
              <p style={{ margin: 0 }}>
                {t("The live streams cannot be reached, so MBL will show still pictures.")}
              </p>
            </Show>
          </div>
        )}
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ margin: 0 }}>
          {notice()}
        </p>
      </Show>
      <Row gap={2}>
        <Button
          variant="secondary"
          disabled={busy() || !loaded() || !url().trim()}
          onClick={() => void test()}
        >
          {t("Test connection")}
        </Button>
        <Button variant="primary" disabled={busy() || !loaded()} onClick={() => void save()}>
          {t("Save")}
        </Button>
      </Row>
    </section>
  );
}
