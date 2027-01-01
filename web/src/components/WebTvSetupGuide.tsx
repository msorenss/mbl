import { createResource, createSignal, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import PluginUpdate from "./PluginUpdate";
import SearxngCard from "./SearxngCard";
import { Button, SegmentedControl } from "./ui";
import YoutubeCard from "./YoutubeCard";

type SearxngCheck = components["schemas"]["SearxngCheck"];
type PluginCheck = components["schemas"]["ExternalPluginCheck"];
export type Platform = "windows" | "mac" | "linux";

/** The yt-dlp extractor's plugin id (its `mbl-plugin.toml`). */
export const YTDLP_PLUGIN = "se.mbl.ytdlp";
const RAW = "https://raw.githubusercontent.com/msorenss/mbl/main";
const YTDLP_FILES = ["Dockerfile", "server.py", "mbl-plugin.toml", "docker-compose.yml"];

/** A random hex secret (32 bytes) for a token or SearXNG's secret key. */
export function randomSecret(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** The platform this browser runs on: a fair guess for the server's in a home. */
export function guessPlatform(agent = navigator.userAgent): Platform {
  if (/Windows/i.test(agent)) return "windows";
  if (/Mac OS X|Macintosh/i.test(agent)) return "mac";
  return "linux";
}

/** Installs Docker: a command on Linux, Docker Desktop elsewhere (null). */
export function dockerCommand(platform: Platform): string | null {
  return platform === "linux" ? "curl -fsSL https://get.docker.com | sudo sh" : null;
}

/** Commands that start SearXNG on `127.0.0.1:8888` with MBL's settings. */
export function searxngCommands(platform: Platform, secret: string): string {
  const compose = `${RAW}/packaging/searxng/docker-compose.yml`;
  const settings = `${RAW}/packaging/searxng/settings.example.yml`;
  if (platform === "windows")
    return [
      "New-Item -ItemType Directory -Force $HOME\\mbl-searxng | Out-Null; Set-Location $HOME\\mbl-searxng",
      `curl.exe -fsSLo docker-compose.yml ${compose}`,
      `curl.exe -fsSLo settings.local.yml ${settings}`,
      `(Get-Content settings.local.yml) -replace 'change-me','${secret}' | Set-Content -Encoding ascii settings.local.yml`,
      "docker compose up -d",
    ].join("\n");
  return [
    "mkdir -p ~/mbl-searxng && cd ~/mbl-searxng",
    `curl -fsSLo docker-compose.yml ${compose}`,
    `curl -fsSLo settings.local.yml ${settings}`,
    `sed -i.bak 's/change-me/${secret}/' settings.local.yml`,
    "docker compose up -d",
  ].join("\n");
}

/** Commands that build and start the yt-dlp extractor on `127.0.0.1:8790` with `token`. */
export function ytdlpCommands(platform: Platform, token: string): string {
  const base = `${RAW}/plugins/ytdlp-extractor`;
  if (platform === "windows")
    return [
      "New-Item -ItemType Directory -Force $HOME\\mbl-ytdlp\\cookies | Out-Null; Set-Location $HOME\\mbl-ytdlp",
      `foreach ($f in ${YTDLP_FILES.map((f) => `"${f}"`).join(",")}) { curl.exe -fsSLO "${base}/$f" }`,
      `"MBL_PLUGIN_TOKEN=${token}" | Set-Content -Encoding ascii .env`,
      "docker compose up -d --build",
    ].join("\n");
  return [
    "mkdir -p ~/mbl-ytdlp/cookies && cd ~/mbl-ytdlp",
    `for f in ${YTDLP_FILES.join(" ")}; do curl -fsSLO "${base}/$f"; done`,
    `echo "MBL_PLUGIN_TOKEN=${token}" > .env`,
    "docker compose up -d --build",
  ].join("\n");
}

/**
 * Commands that update the yt-dlp extractor where it was set up: Docker knows its folder. The
 * token (.env) and the cookies stay. Built without the cache, or yt-dlp itself stays old.
 */
export function ytdlpUpdateCommands(platform: Platform): string {
  const base = `${RAW}/plugins/ytdlp-extractor`;
  const label = "com.docker.compose.project.working_dir";
  if (platform === "windows")
    return [
      `$dir = (docker inspect mbl-ytdlp | ConvertFrom-Json).Config.Labels.'${label}'`,
      "if ($dir) {",
      "  Set-Location $dir; New-Item -ItemType Directory -Force cookies | Out-Null",
      `  foreach ($f in ${YTDLP_FILES.map((f) => `"${f}"`).join(",")}) { curl.exe -fsSLO "${base}/$f" }`,
      "  docker compose build --pull --no-cache; if ($?) { docker compose up -d }",
      "}",
    ].join("\n");
  return [
    `dir=$(docker inspect mbl-ytdlp --format '{{index .Config.Labels "${label}"}}') &&`,
    'cd "$dir" && mkdir -p cookies &&',
    `for f in ${YTDLP_FILES.join(" ")}; do curl -fsSLO "${base}/$f"; done &&`,
    "docker compose build --pull --no-cache && docker compose up -d",
  ].join("\n");
}

const card = {
  display: "grid",
  gap: "10px",
  padding: "14px 16px",
  border: "1px solid var(--border)",
  "border-radius": "var(--radius-md)",
} as const;

/** A command block with a Copy button. */
export function Command(props: { text: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = createSignal(false);
  let pre!: HTMLPreElement;
  const copy = async () => {
    try {
      if (navigator.clipboard) await navigator.clipboard.writeText(props.text);
      else {
        // Browsers keep the clipboard for HTTPS, and a new server is opened over HTTP.
        const range = document.createRange();
        range.selectNodeContents(pre);
        const selection = window.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
        if (!document.execCommand("copy")) return;
      }
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      setCopied(false);
    }
  };
  return (
    <div style={{ position: "relative" }}>
      <pre
        ref={pre}
        style={{
          margin: 0,
          padding: "10px 12px",
          "padding-right": "84px",
          background: "var(--bg-base)",
          border: "1px solid var(--border)",
          "border-radius": "var(--radius-md)",
          "font-size": "12px",
          "white-space": "pre-wrap",
          "word-break": "break-all",
        }}
      >
        {props.text}
      </pre>
      <span style={{ position: "absolute", top: "6px", right: "6px" }}>
        <Button size="sm" variant="secondary" onClick={() => void copy()}>
          {copied() ? t("Copied") : t("Copy")}
        </Button>
      </span>
    </div>
  );
}

/**
 * Administration → Plugins → Online sources: how to run SearXNG (WebTV's web search) and the
 * yt-dlp plugin (YouTube) next to MBL, with commands to copy, a test for each, and **Add to
 * MBL** for the plugin without pasting its manifest or token.
 */
export default function WebTvSetupGuide() {
  const { t } = useI18n();
  const [platform, setPlatform] = createSignal<Platform>(guessPlatform());
  const secret = randomSecret();
  const [token, setToken] = createSignal(randomSecret());
  const [address, setAddress] = createSignal("http://127.0.0.1:8790");
  const [busy, setBusy] = createSignal("");
  const [searx, setSearx] = createSignal<SearxngCheck>();
  const [plugin, setPlugin] = createSignal<PluginCheck>();
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const [installed, { refetch }] = createResource(async () => {
    const res = await client.GET("/api/v1/plugin-host/plugins");
    const plugin = (res.data ?? []).find(
      (p) => (p.manifest as unknown as { id: string }).id === YTDLP_PLUGIN,
    );
    return plugin ? { managed: plugin.managed } : null;
  });
  /** The admin's own container, not the programs MBL runs. */
  const container = () => installed() && !installed()?.managed;

  const testSearx = async () => {
    setBusy("searx");
    setError("");
    const res = await client.POST("/api/v1/online/searxng/check", { body: {} });
    setBusy("");
    if (!res.data) {
      setSearx(undefined);
      setError(apiErrorMessage(res.error, "Could not test SearXNG."));
      return;
    }
    setSearx(res.data);
  };

  const testPlugin = async () => {
    setBusy("plugin");
    setError("");
    setNotice("");
    const res = await client.POST("/api/v1/plugin-host/plugins/{id}/check", {
      params: { path: { id: YTDLP_PLUGIN } },
    });
    setBusy("");
    if (!res.data) {
      setPlugin(undefined);
      setError(apiErrorMessage(res.error, "Could not test the plugin."));
      return;
    }
    setPlugin(res.data);
  };

  const addPlugin = async () => {
    setBusy("add");
    setError("");
    setNotice("");
    const res = await client.POST("/api/v1/plugin-host/plugins/external/connect", {
      body: { baseUrl: address().trim(), token: token() },
    });
    setBusy("");
    if (!res.data) {
      setError(apiErrorMessage(res.error, "Could not add the plugin."));
      return;
    }
    setNotice(t("Added. YouTube links now play in WebTV."));
    void refetch();
  };

  return (
    <section style={{ display: "grid", gap: "14px", "margin-bottom": "20px" }}>
      <div>
        <h3 style={{ margin: "0 0 4px" }}>{t("Setup guide")}</h3>
        <p class="mbl-help" style={{ margin: 0 }}>
          {t(
            "WebTV searches the web with SearXNG and plays YouTube with yt-dlp. MBL can run both itself: turn them on here. Docker is only for running them in containers instead, with the commands on the machine MBL runs on.",
          )}
        </p>
        <p class="mbl-help" style={{ margin: "8px 0 0" }}>
          {t(
            "MBL comes with no videos, lyrics or karaoke files. The yt-dlp plugin is optional and not part of MBL: you add it if you choose to, and your own server fetches what you play. You are responsible for following the terms of the sites you use, such as YouTube and USDB, and the copyright law where you live.",
          )}
        </p>
      </div>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger-text)", margin: 0 }}>
          {error()}
        </p>
      </Show>

      <div style={card}>
        <strong>{t("1. Internet search (SearXNG)")}</strong>
        <SearxngCard onChanged={() => setSearx(undefined)} />
        <details>
          <summary>{t("In a container instead (Docker)…")}</summary>
          <div style={{ "margin-top": "10px" }}>
            <Command text={searxngCommands(platform(), secret)} />
          </div>
        </details>
        <div>
          <Button size="sm" disabled={busy() === "searx"} onClick={() => void testSearx()}>
            {busy() === "searx" ? t("Testing…") : t("Test SearXNG")}
          </Button>
        </div>
        <Show when={searx()}>
          {(check) => (
            <div role="status" style={{ display: "grid", gap: "4px" }}>
              <Show when={check().ok}>
                <div style={{ color: "var(--success-text)" }}>
                  {`Works: ${check().results} results in ${check().elapsedMs} ms.`}
                </div>
              </Show>
              <Show when={check().problem}>
                <div style={{ color: check().ok ? undefined : "var(--danger-text)" }}>
                  {check().problem}
                </div>
              </Show>
              <Show when={check().slowEngines.length > 0}>
                <div style={{ color: "var(--text-secondary)", "font-size": "smaller" }}>
                  {t("Engines that did not answer:")} {check().slowEngines.join(", ")}
                </div>
              </Show>
            </div>
          )}
        </Show>
      </div>

      <div style={card}>
        <strong>{t("2. YouTube (yt-dlp plugin)")}</strong>
        <YoutubeCard onChanged={() => void refetch()} />
        <Show when={!installed()?.managed}>
          <details open={Boolean(container())}>
            <summary>{t("In a container instead (Docker)…")}</summary>
            <div style={{ display: "grid", gap: "10px", "margin-top": "10px" }}>
              <Show when={container()}>
                <span style={{ color: "var(--success-text)" }}>
                  {t("The plugin is added to MBL.")}
                </span>
                <PluginUpdate />
              </Show>
              <Command text={ytdlpCommands(platform(), token())} />
              <small style={{ color: "var(--text-secondary)" }}>
                {t(
                  "The token in these commands is the plugin's password: MBL gets it when you add the plugin. Don't share it.",
                )}{" "}
                <Button size="sm" variant="ghost" onClick={() => setToken(randomSecret())}>
                  {t("New token")}
                </Button>
              </small>
              <small style={{ color: "var(--text-secondary)" }}>
                {t(
                  "Optional: YouTube asks for a sign-in for some videos. Save an account's cookies as cookies/cookies.txt in the plugin's folder and the plugin uses them for those videos only. MBL never sees them. Use an account made for this, because YouTube may limit it.",
                )}{" "}
                <a
                  href="https://github.com/msorenss/mbl/tree/main/plugins/ytdlp-extractor#when-youtube-asks-for-a-sign-in"
                  target="_blank"
                  rel="noreferrer"
                >
                  {t("How to export cookies")}
                </a>
              </small>
              <label style={{ display: "grid", gap: "4px", "font-size": "13px" }}>
                <span>{t("Plugin address")}</span>
                <input
                  value={address()}
                  onInput={(e) => setAddress(e.currentTarget.value)}
                  style={{
                    padding: "8px 10px",
                    "border-radius": "var(--radius-md)",
                    border: "1px solid var(--border)",
                    background: "var(--bg-base)",
                    color: "var(--text-primary)",
                  }}
                />
              </label>
              <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
                <Button size="sm" disabled={busy() === "add"} onClick={() => void addPlugin()}>
                  {busy() === "add" ? t("Adding…") : t("Add to MBL")}
                </Button>
                <Show when={container()}>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={busy() === "plugin"}
                    onClick={() => void testPlugin()}
                  >
                    {busy() === "plugin" ? t("Testing…") : t("Test the plugin")}
                  </Button>
                </Show>
              </div>
              <Show when={notice()}>
                <span role="status" style={{ color: "var(--success-text)" }}>
                  {notice()}
                </span>
              </Show>
              <Show when={plugin()}>
                {(check) => (
                  <span
                    role="status"
                    style={{
                      color: check().problem ? "var(--danger-text)" : "var(--success-text)",
                    }}
                  >
                    {check().problem ?? t("The plugin answers and takes MBL's token.")}
                  </span>
                )}
              </Show>
            </div>
          </details>
        </Show>
      </div>

      <div style={card}>
        <strong>{t("3. Docker (only for the containers)")}</strong>
        <SegmentedControl
          ariaLabel={t("Operating system")}
          value={platform()}
          onChange={setPlatform}
          options={[
            { value: "windows", label: "Windows" },
            { value: "mac", label: "macOS" },
            { value: "linux", label: "Linux" },
          ]}
        />
        <Show
          when={dockerCommand(platform())}
          fallback={
            <span>
              {t("Install Docker Desktop and start it:")}{" "}
              <a
                href="https://www.docker.com/products/docker-desktop/"
                target="_blank"
                rel="noreferrer"
              >
                docker.com
              </a>
            </span>
          }
        >
          {(command) => <Command text={command()} />}
        </Show>
      </div>
    </section>
  );
}
