import { A } from "@solidjs/router";
import { createResource, createSignal, For, type JSX, Show } from "solid-js";
import client from "../../api/client";
import { serverReason } from "../../api/errors";
import ArrSettings from "../../components/ArrSettings";
import CameraSettings from "../../components/CameraSettings";
import EmailSettings from "../../components/EmailSettings";
import JellyfinSettings from "../../components/JellyfinSettings";
import LdapSettings from "../../components/LdapSettings";
import LyricsSettings from "../../components/LyricsSettings";
import MaintenanceSettings from "../../components/MaintenanceSettings";
import OpenSubtitlesSettings from "../../components/OpenSubtitlesSettings";
import RatingsSettings from "../../components/RatingsSettings";
import { RestartServerControl } from "../../components/RestartServerControl";
import SettingsSections from "../../components/SettingsSections";
import SpotifySettings from "../../components/SpotifySettings";
import SsoSettings from "../../components/SsoSettings";
import StorageCheck from "../../components/StorageCheck";
import TraktSettings from "../../components/TraktSettings";
import UsdbSettings from "../../components/UsdbSettings";
import { Button } from "../../components/ui";
import { AppIcon, type AppIconName } from "../../components/ui/AppIcon";
import WebhookSettings from "../../components/WebhookSettings";
import { useToast } from "../../context/ToastContext";
import { useI18n } from "../../i18n";
import { certificationCountryOptions } from "../../utils/certificationCountries";
import { metadataLanguageOptions } from "../../utils/metadataLanguages";

export default function Settings() {
  const { showToast } = useToast();
  const { t, locale } = useI18n();

  // Server & TMDB state
  const [serverName, setServerName] = createSignal("Media Box Lounge");
  const [apiKey, setApiKey] = createSignal("");
  const [showKey, setShowKey] = createSignal(false);
  const [saving, setSaving] = createSignal(false);
  const [testing, setTesting] = createSignal(false);
  const [testResult, setTestResult] = createSignal<{ success: boolean; message: string } | null>(
    null,
  );

  // Library Scanning & Automation state
  const [autoScanOnChange, setAutoScanOnChange] = createSignal(true);
  const [periodicInterval, setPeriodicInterval] = createSignal(60);
  const [autoFetchMissingMetadata, setAutoFetchMissingMetadata] = createSignal(true);
  const [certificationCountry, setCertificationCountry] = createSignal("US");
  const [metadataLanguage, setMetadataLanguage] = createSignal("en-US");

  // Home Assistant & MQTT state
  const [mqttEnabled, setMqttEnabled] = createSignal(false);
  const [mqttBrokerUrl, setMqttBrokerUrl] = createSignal("mqtt://localhost:1883");
  const [mqttUsername, setMqttUsername] = createSignal("");
  const [mqttPassword, setMqttPassword] = createSignal("");
  const [showMqttPassword, setShowMqttPassword] = createSignal(false);
  const [mqttTopicPrefix, setMqttTopicPrefix] = createSignal("mbl/media_lounge_box");

  const [serverInfo, { refetch: refetchServerInfo }] = createResource(async () => {
    try {
      const res = await client.GET("/api/v1/system/info");
      return res.data;
    } catch {
      return undefined;
    }
  });

  const [updateInfo, { refetch: refetchUpdate }] = createResource(async () => {
    try {
      const res = await client.GET("/api/v1/system/update");
      return res.data;
    } catch {
      return undefined;
    }
  });
  const [checkingUpdate, setCheckingUpdate] = createSignal(false);

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const res = await client.GET("/api/v1/system/update", {
        params: { query: { force: true } },
      });
      if (res.data) {
        await refetchUpdate();
        if (res.data.updateAvailable) {
          showToast({
            title: "Update available",
            message: `MBL v${res.data.latestVersion} is available to install!`,
            type: "info",
          });
        } else {
          showToast({
            title: "Up to date",
            message: `MBL v${res.data.currentVersion} is the latest release.`,
            type: "success",
          });
        }
      }
    } catch {
      showToast({
        title: "Update check failed",
        message: "Could not reach GitHub to check for updates.",
        type: "error",
      });
    } finally {
      setCheckingUpdate(false);
    }
  };

  const [settings, { refetch }] = createResource(async () => {
    const res = await client.GET("/api/v1/system/settings");
    if (res.data) {
      setServerName(res.data.serverName || "Media Box Lounge");
      setAutoScanOnChange(res.data.autoScanOnChange ?? true);
      setPeriodicInterval(res.data.periodicScanIntervalMinutes ?? 60);
      setAutoFetchMissingMetadata(res.data.autoFetchMissingMetadata ?? true);
      setCertificationCountry(res.data.metadataCertificationCountry || "US");
      setMetadataLanguage(res.data.metadataLanguage || "en-US");
      setMqttEnabled(Boolean(res.data.mqttEnabled));
      setMqttBrokerUrl(res.data.mqttBrokerUrl || "mqtt://localhost:1883");
      setMqttUsername(res.data.mqttUsername || "");
      setMqttTopicPrefix(res.data.mqttTopicPrefix || "mbl/media_lounge_box");
      return res.data;
    }
    throw new Error("Could not load system settings.");
  });

  // The saved TMDB key is never sent back: an empty field keeps it, Remove key clears it.
  const handleSave = async (e?: Event, clearTmdbKey = false) => {
    e?.preventDefault();
    setSaving(true);
    setTestResult(null);
    try {
      const res = await client.PATCH("/api/v1/system/settings", {
        body: {
          serverName: serverName().trim() || undefined,
          tmdbApiKey: clearTmdbKey ? "" : apiKey().trim() || undefined,
          autoScanOnChange: autoScanOnChange(),
          periodicScanIntervalMinutes: Number(periodicInterval()),
          autoFetchMissingMetadata: autoFetchMissingMetadata(),
          metadataCertificationCountry: certificationCountry(),
          metadataLanguage: metadataLanguage(),
          mqttEnabled: mqttEnabled(),
          mqttBrokerUrl: mqttBrokerUrl().trim() || undefined,
          mqttUsername: mqttUsername().trim() || undefined,
          mqttPassword: mqttPassword().trim() || undefined,
          mqttTopicPrefix: mqttTopicPrefix().trim() || undefined,
        },
      });
      if (res.data) {
        setApiKey("");
        await refetch();
        showToast({
          title: "Settings saved",
          message: "Media Box Lounge server settings successfully saved and applied.",
          type: "success",
        });
      } else {
        throw new Error("Could not save settings.");
      }
    } catch (err: unknown) {
      showToast({
        title: "Save failed",
        message: err instanceof Error ? err.message : "Failed to update settings.",
        type: "error",
      });
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await client.POST("/api/v1/system/settings/test-tmdb", {
        body: { apiKey: apiKey().trim() || undefined },
      });
      if (res.data?.success) {
        setTestResult({ success: true, message: res.data.message });
        showToast({
          title: "Connection successful",
          message: res.data.message,
          type: "success",
        });
      } else {
        const errorMsg = serverReason(res.error) || "TMDB connection test failed.";
        setTestResult({ success: false, message: errorMsg });
        showToast({
          title: "Connection failed",
          message: errorMsg,
          type: "error",
        });
      }
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : "Failed to connect to TMDB.";
      setTestResult({ success: false, message: msg });
      showToast({
        title: "Connection failed",
        message: msg,
        type: "error",
      });
    } finally {
      setTesting(false);
    }
  };

  const handleClearTmdb = async () => {
    setApiKey("");
    await handleSave(undefined, true);
  };

  const version = () => serverInfo()?.version || __MBL_VERSION__;

  const failedToLoad = () => (
    <Show when={settings.error}>
      <div class="mbl-result" data-tone="error" role="alert">
        Could not load settings. Please refresh the page.
      </div>
    </Show>
  );

  const aboutServer = () => (
    <section class="mbl-card-section">
      <div class="mbl-card-head">
        <div>
          <h2>About this server</h2>
          <p>Version, updates and restarting MBL.</p>
        </div>
        <span class="mbl-pill" data-tone="accent">
          v{version()}
        </span>
      </div>
      <dl class="mbl-facts">
        <div>
          <dt>Version</dt>
          <dd>v{version()}</dd>
        </div>
        <div>
          <dt>Build</dt>
          <dd style={{ "font-family": "var(--font-mono, monospace)" }}>
            {serverInfo()?.gitCommit || __MBL_GIT_COMMIT__}
          </dd>
        </div>
        <div>
          <dt>Built</dt>
          <dd>{serverInfo()?.buildTime || __MBL_BUILD_DATE__}</dd>
        </div>
        <div>
          <dt>Platform</dt>
          <dd>
            {serverInfo()?.os || "linux"} {serverInfo()?.arch || "arm64"} (
            {serverInfo()?.platformProfile || "standard"})
            {serverInfo()?.npuProfile && serverInfo()?.npuProfile !== "none"
              ? ` · ${serverInfo()?.npuProfile}`
              : ""}
          </dd>
        </div>
      </dl>

      <div class="mbl-actions" style={{ "margin-top": "18px", "justify-content": "space-between" }}>
        <div>
          <strong style={{ "font-size": "14px" }}>
            <Show when={updateInfo()?.updateAvailable} fallback={<>MBL is up to date</>}>
              <span style={{ color: "var(--accent-text)" }}>
                Update available: v{updateInfo()?.latestVersion}
              </span>
            </Show>
          </strong>
          <div class="mbl-help">
            <Show
              when={updateInfo()?.updateAvailable}
              fallback={
                updateInfo()?.checkedAt
                  ? `Last checked: ${new Date(updateInfo()!.checkedAt).toLocaleTimeString()}`
                  : "Checking GitHub for releases..."
              }
            >
              {updateInfo()?.releaseName || `Release v${updateInfo()?.latestVersion}`}
              {updateInfo()?.publishedAt
                ? ` · ${new Date(updateInfo()!.publishedAt!).toLocaleDateString()}`
                : ""}
            </Show>
          </div>
        </div>
        <div class="mbl-actions">
          <Show when={updateInfo()?.updateAvailable}>
            <a
              class="mbl-button-link"
              href={updateInfo()?.downloadUrl || updateInfo()?.htmlUrl}
              target="_blank"
              rel="noreferrer"
            >
              {updateInfo()?.downloadUrl
                ? `Download ${updateInfo()?.assetName || "Update"}`
                : "View release"}
            </a>
          </Show>
          <Button
            variant="outline"
            size="sm"
            onClick={handleCheckUpdate}
            disabled={checkingUpdate()}
          >
            {checkingUpdate() ? "Checking..." : "Check for Updates"}
          </Button>
          <a
            href="https://github.com/msorenss/mbl/releases"
            target="_blank"
            rel="noreferrer"
            class="mbl-help"
          >
            GitHub ↗
          </a>
        </div>
      </div>

      <div style={{ "margin-top": "18px" }}>
        <RestartServerControl onRestart={() => void refetchServerInfo()} />
      </div>
    </section>
  );

  const serverNameCard = () => (
    <section class="mbl-card-section">
      <h2>Server name</h2>
      <form class="mbl-fields" onSubmit={handleSave}>
        <div class="mbl-field mbl-field-narrow">
          <label for="server-name">Server name</label>
          <input
            id="server-name"
            type="text"
            value={serverName()}
            onInput={(e) => setServerName(e.currentTarget.value)}
            placeholder="Media Box Lounge"
          />
          <span class="mbl-help">Shown to apps, TVs and linked servers that find MBL.</span>
        </div>
        <div class="mbl-actions">
          <Button type="submit" variant="primary" size="md" disabled={saving()}>
            {saving() ? "Saving…" : "Save settings"}
          </Button>
        </div>
      </form>
    </section>
  );

  const metadataCard = () => (
    <section class="mbl-card-section">
      <div class="mbl-card-head">
        <div>
          <h2>Metadata from TMDB</h2>
          <p>Titles, plots, artwork, cast and age ratings from The Movie Database.</p>
        </div>
        <span class="mbl-pill" data-tone={settings()?.tmdbConfigured ? "ok" : undefined}>
          {settings()?.tmdbConfigured ? "● TMDB Configured" : "○ Local NFO only"}
        </span>
      </div>
      <form class="mbl-fields" onSubmit={handleSave}>
        <div class="mbl-field">
          <label for="tmdb-key">TMDB API Key (v3 Key or v4 Read Access Token)</label>
          <div class="mbl-inline">
            <input
              id="tmdb-key"
              type={showKey() ? "text" : "password"}
              value={apiKey()}
              onInput={(e) => setApiKey(e.currentTarget.value)}
              placeholder="e.g. 3a7b8c... or v4 JWT token"
              spellcheck={false}
              autocomplete="off"
              style={{ "font-family": "var(--font-mono, monospace)" }}
            />
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => setShowKey(!showKey())}
              title={showKey() ? "Hide API key" : "Show API key"}
            >
              {showKey() ? "Hide" : "Show"}
            </Button>
          </div>
          <span class="mbl-help">
            Need an API key? Get one for free at{" "}
            <a href="https://www.themoviedb.org/settings/api" target="_blank" rel="noreferrer">
              themoviedb.org/settings/api
            </a>
            .
          </span>
        </div>

        <div class="mbl-fields-grid">
          <div class="mbl-field">
            <label for="metadata-language">Metadata language</label>
            <select
              id="metadata-language"
              value={metadataLanguage()}
              onChange={(e) => setMetadataLanguage(e.currentTarget.value)}
            >
              <For each={metadataLanguageOptions(metadataLanguage(), locale())}>
                {(option) => <option value={option.code}>{option.label}</option>}
              </For>
            </select>
            <span class="mbl-help">
              Titles, plots and episode names from TMDB in this language; text nobody translated
              comes in English. Press Refresh TMDB on a library to update it.
            </span>
          </div>
          <div class="mbl-field">
            <label for="certification-country">Age-rating country</label>
            <select
              id="certification-country"
              value={certificationCountry()}
              onChange={(e) => setCertificationCountry(e.currentTarget.value)}
            >
              <For each={certificationCountryOptions(certificationCountry(), locale())}>
                {(option) => <option value={option.code}>{option.label}</option>}
              </For>
            </select>
            <span class="mbl-help">
              Titles get this country's age rating, otherwise the US one. Profiles with an age limit
              use it.
            </span>
          </div>
        </div>

        <Show when={testResult()}>
          <div class="mbl-result" data-tone={testResult()?.success ? "ok" : "error"} role="alert">
            {testResult()?.success ? "✓ " : "✕ "}
            {testResult()?.message}
          </div>
        </Show>

        <div class="mbl-actions">
          <Button type="submit" variant="primary" size="md" disabled={saving() || testing()}>
            {saving() ? "Saving…" : "Save settings"}
          </Button>
          <Button
            type="button"
            variant="outline"
            size="md"
            disabled={saving() || testing() || !(apiKey().trim() || settings()?.tmdbConfigured)}
            onClick={handleTest}
          >
            {testing() ? "Testing…" : "Test connection"}
          </Button>
          <Show when={settings()?.tmdbConfigured}>
            <Button
              type="button"
              variant="danger"
              size="md"
              disabled={saving() || testing()}
              onClick={handleClearTmdb}
            >
              Remove key
            </Button>
          </Show>
        </div>
      </form>
    </section>
  );

  const scanningCard = () => (
    <section class="mbl-card-section">
      <div class="mbl-card-head">
        <div>
          <h2>{t("libraryScanningTitle")}</h2>
          <p>{t("libraryScanningDesc")}</p>
        </div>
      </div>
      <form class="mbl-fields" onSubmit={handleSave}>
        <label class="mbl-check">
          <input
            type="checkbox"
            class="mbl-switch"
            checked={autoScanOnChange()}
            onChange={(e) => setAutoScanOnChange(e.currentTarget.checked)}
          />
          <span>
            <strong>{t("autoScanOnChange")}</strong>
            <span class="mbl-help">{t("autoScanOnChangeHelp")}</span>
          </span>
        </label>
        <label class="mbl-check">
          <input
            type="checkbox"
            class="mbl-switch"
            checked={autoFetchMissingMetadata()}
            onChange={(e) => setAutoFetchMissingMetadata(e.currentTarget.checked)}
          />
          <span>
            <strong>{t("autoFetchMissingMetadata")}</strong>
            <span class="mbl-help">{t("autoFetchMissingMetadataHelp")}</span>
          </span>
        </label>
        <div class="mbl-field mbl-field-narrow">
          <label for="periodic-interval">{t("periodicScanInterval")}</label>
          <select
            id="periodic-interval"
            value={periodicInterval()}
            onChange={(e) => setPeriodicInterval(Number(e.currentTarget.value))}
          >
            <option value="0">{t("periodicScanDisabled")}</option>
            <option value="15">{t("periodicScan15m")}</option>
            <option value="30">{t("periodicScan30m")}</option>
            <option value="60">{t("periodicScan1h")}</option>
            <option value="360">{t("periodicScan6h")}</option>
            <option value="1440">{t("periodicScan24h")}</option>
          </select>
        </div>
        <div class="mbl-actions">
          <Button type="submit" variant="primary" size="md" disabled={saving()}>
            {saving() ? "Saving…" : "Save automation settings"}
          </Button>
        </div>
      </form>
    </section>
  );

  const mqttCard = () => (
    <section class="mbl-card-section">
      <div class="mbl-card-head">
        <div>
          <h2>Home Assistant & MQTT Automation</h2>
          <p>Players as Home Assistant devices, live telemetry & incoming control commands</p>
        </div>
        <label class="mbl-check" style={{ "align-items": "center" }}>
          <input
            type="checkbox"
            class="mbl-switch"
            checked={mqttEnabled()}
            onChange={(e) => setMqttEnabled(e.currentTarget.checked)}
          />
          <strong>{mqttEnabled() ? "Enabled" : "Disabled"}</strong>
        </label>
      </div>
      <p>
        Connect Media Box Lounge to Home Assistant via MQTT discovery. Each player appears as a
        device with sensors (state, title, position), buttons (play, pause, stop, next and previous
        episode) and volume and position controls.
      </p>
      <form class="mbl-fields" onSubmit={handleSave}>
        <div class="mbl-fields-grid">
          <div class="mbl-field">
            <label for="mqtt-broker">Broker URL</label>
            <input
              id="mqtt-broker"
              type="text"
              value={mqttBrokerUrl()}
              onInput={(e) => setMqttBrokerUrl(e.currentTarget.value)}
              placeholder="mqtt://192.168.1.50:1883"
              disabled={!mqttEnabled()}
              style={{ "font-family": "var(--font-mono, monospace)" }}
            />
          </div>
          <div class="mbl-field">
            <label for="mqtt-prefix">Topic prefix</label>
            <input
              id="mqtt-prefix"
              type="text"
              value={mqttTopicPrefix()}
              onInput={(e) => setMqttTopicPrefix(e.currentTarget.value)}
              placeholder="mbl/media_lounge_box"
              disabled={!mqttEnabled()}
              style={{ "font-family": "var(--font-mono, monospace)" }}
            />
          </div>
          <div class="mbl-field">
            <label for="mqtt-user">Username (optional)</label>
            <input
              id="mqtt-user"
              type="text"
              value={mqttUsername()}
              onInput={(e) => setMqttUsername(e.currentTarget.value)}
              placeholder="homeassistant"
              disabled={!mqttEnabled()}
            />
          </div>
          <div class="mbl-field">
            <label for="mqtt-pass">Password (optional)</label>
            <div class="mbl-inline">
              <input
                id="mqtt-pass"
                type={showMqttPassword() ? "text" : "password"}
                value={mqttPassword()}
                onInput={(e) => setMqttPassword(e.currentTarget.value)}
                placeholder="••••••••"
                disabled={!mqttEnabled()}
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => setShowMqttPassword(!showMqttPassword())}
                disabled={!mqttEnabled()}
              >
                {showMqttPassword() ? "Hide" : "Show"}
              </Button>
            </div>
          </div>
        </div>
        <div class="mbl-actions">
          <Button type="submit" variant="primary" size="md" disabled={saving()}>
            {saving() ? "Saving…" : "Save MQTT settings"}
          </Button>
        </div>
      </form>
    </section>
  );

  const links = (
    items: { href: string; icon: AppIconName; title: string; text: string }[],
  ): JSX.Element => (
    <div class="mbl-link-cards">
      <For each={items}>
        {(item) => (
          <A class="mbl-link-card" href={item.href}>
            <AppIcon name={item.icon} size={20} />
            <span>
              <strong>{t(item.title)}</strong>
              <small>{t(item.text)}</small>
            </span>
          </A>
        )}
      </For>
    </div>
  );

  return (
    <SettingsSections
      title={t("serverSettings")}
      intro={t("Everything the server does for all users, in groups.")}
      label={t("Settings groups")}
      sections={[
        {
          id: "general",
          label: "General",
          icon: "settings",
          description: "The server itself: name, version, updates and database care.",
          content: () => (
            <>
              {failedToLoad()}
              {aboutServer()}
              {serverNameCard()}
              <MaintenanceSettings />
              {links([
                {
                  href: "/account?section=files",
                  icon: "libraries",
                  title: "Files to another server",
                  text: "Take along what MBL has made to another server, or bring it here.",
                },
              ])}
            </>
          ),
        },
        {
          id: "metadata",
          label: "Libraries & metadata",
          icon: "libraries",
          description: "Where titles, artwork, ratings and subtitles come from, and when to scan.",
          content: () => (
            <>
              {failedToLoad()}
              {metadataCard()}
              {scanningCard()}
              <RatingsSettings />
              <OpenSubtitlesSettings />
              <LyricsSettings />
              <UsdbSettings />
            </>
          ),
        },
        {
          id: "accounts",
          label: "Users & sign-in",
          icon: "users",
          description:
            "Single sign-on, email for password resets and sign-in codes, and the Trakt app for users.",
          content: () => (
            <>
              {links([
                {
                  href: "/admin/users",
                  icon: "users",
                  title: "Users",
                  text: "Accounts, profiles, invitations and library access",
                },
              ])}
              <SsoSettings />
              <LdapSettings />
              <EmailSettings />
              <TraktSettings />
            </>
          ),
        },
        {
          id: "integrations",
          label: "Integrations",
          icon: "plugins",
          description:
            "Cameras, Home Assistant, Spotify, webhooks and the download services that fetch requests.",
          content: () => (
            <>
              {links([
                {
                  href: "/admin/plugins",
                  icon: "plugins",
                  title: "Plugins",
                  text: "Install, update and configure plugins",
                },
                {
                  href: "/admin/ai",
                  icon: "ai-agents",
                  title: "AI",
                  text: "The assistant, agents, engines, models and voices",
                },
              ])}
              {failedToLoad()}
              <CameraSettings />
              {mqttCard()}
              <JellyfinSettings />
              <SpotifySettings />
              <WebhookSettings />
              <ArrSettings />
              <StorageCheck />
            </>
          ),
        },
      ]}
    />
  );
}
