import { createSignal, For, onMount, Show } from "solid-js";
import client, { getStoredToken } from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";
import BuiltInSources from "../../components/BuiltInSources";
import PluginSettingsForm from "../../components/PluginSettingsForm";
import PluginUpdate from "../../components/PluginUpdate";
import SearxngCard from "../../components/SearxngCard";
import { Badge, Button, Dialog, Row, SegmentedControl, Switch } from "../../components/ui";
import WebTvSetupGuide, { YTDLP_PLUGIN } from "../../components/WebTvSetupGuide";
import YoutubeCard from "../../components/YoutubeCard";
import { useI18n } from "../../i18n";

type Installed = components["schemas"]["InstalledPlugin"];
type InstallResult = components["schemas"]["InstallResult"];
type Catalog = components["schemas"]["Catalog"];
type Repository = components["schemas"]["PluginRepository"];

interface Manifest {
  id: string;
  name: string;
  version: string;
  description?: string;
  author?: string;
  kind: string;
  capabilities: string[];
  hosts: string[];
  extracts?: string[];
  settings?: unknown;
}

interface Health {
  calls: number;
  failures: number;
  pausedUntilMs?: number;
  lastError?: string;
}

/** What an approval covers: shown before the admin agrees. */
interface ApprovalRequest {
  id: string;
  name: string;
  version: string;
  capabilities: string[];
  hosts: string[];
  extracts: string[];
  /** Capabilities MBL does not ask plugins for yet. */
  unusedCapabilities: string[];
}

const manifestOf = (p: Installed) => p.manifest as unknown as Manifest;
const healthOf = (p: Installed) => (p.health ?? null) as Health | null;

/** Administration → Plugins: installed plugins, the repository catalogue and repositories. */
export default function Plugins() {
  const { t } = useI18n();
  type Tab = "installed" | "catalog" | "repositories" | "sources";
  const wantedTab = new URLSearchParams(window.location.search).get("tab");
  const [tab, setTab] = createSignal<Tab>(
    wantedTab === "catalog" || wantedTab === "repositories" || wantedTab === "sources"
      ? wantedTab
      : "installed",
  );
  const [plugins, setPlugins] = createSignal<Installed[]>([]);
  const [catalog, setCatalog] = createSignal<Catalog | null>(null);
  const [repositories, setRepositories] = createSignal<Repository[]>([]);
  const [newRepository, setNewRepository] = createSignal("");
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [approval, setApproval] = createSignal<ApprovalRequest | null>(null);
  const [settingsFor, setSettingsFor] = createSignal<Installed | null>(null);
  let fileInput: HTMLInputElement | undefined;
  const [external, setExternal] = createSignal({ manifest: "", baseUrl: "", token: "" });

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      await work();
    } catch (cause) {
      setError(apiErrorMessage(cause, t("The plugin action failed.")));
    } finally {
      setBusy(false);
    }
  };

  const loadPlugins = async () => {
    const result = await client.GET("/api/v1/plugin-host/plugins");
    if (!result.data)
      throw new Error(apiErrorMessage(result.error, t("Could not load the plugins.")));
    setPlugins(result.data);
  };

  const loadRepositories = async () => {
    const result = await client.GET("/api/v1/plugin-host/repositories");
    if (result.data) setRepositories(result.data);
  };

  const loadCatalog = async (refresh: boolean) => {
    const result = await client.GET("/api/v1/plugin-host/catalog", {
      params: { query: { refresh } },
    });
    if (!result.data)
      throw new Error(apiErrorMessage(result.error, t("Could not load the catalogue.")));
    setCatalog(result.data);
  };

  onMount(() =>
    run(async () => {
      await Promise.all([loadPlugins(), loadRepositories()]);
      if (tab() === "catalog") await loadCatalog(false);
    }),
  );

  /** After an install: activate, or ask for approval. */
  const handleInstall = async (result: InstallResult) => {
    if (result.state === "active") {
      setNotice(`${result.id} ${result.version} is installed.`);
    } else {
      const name = plugins().find((p) => manifestOf(p).id === result.id)?.manifest.name;
      setApproval({
        id: result.id,
        name: (name as string | undefined) ?? result.id,
        version: result.version,
        capabilities: result.capabilities,
        hosts: result.hosts,
        extracts: result.extracts,
        unusedCapabilities: result.unusedCapabilities,
      });
    }
    await loadPlugins();
  };

  const install = (repository: string, id: string) =>
    run(async () => {
      const result = await client.POST("/api/v1/plugin-host/plugins", {
        body: { repository, id },
      });
      if (!result.data)
        throw new Error(apiErrorMessage(result.error, t("The installation failed.")));
      await handleInstall(result.data);
      await loadCatalog(false);
    });

  const upload = (file: File) =>
    run(async () => {
      const token = getStoredToken();
      const response = await fetch("/api/v1/plugin-host/plugins/upload", {
        method: "POST",
        headers: {
          "Content-Type": "application/zip",
          ...(token ? { Authorization: `Bearer ${token}` } : {}),
        },
        body: file,
      });
      const body = await response.json().catch(() => null);
      if (!response.ok) throw new Error(apiErrorMessage(body, t("The installation failed.")));
      await handleInstall(body as InstallResult);
    });

  /** Register a plugin that runs as its own service (for example the yt-dlp extractor). */
  const addExternal = () =>
    run(async () => {
      const form = external();
      const res = await client.POST("/api/v1/plugin-host/plugins/external", {
        body: {
          manifest: form.manifest,
          baseUrl: form.baseUrl.trim(),
          token: form.token.trim(),
        },
      });
      if (!res.data)
        throw new Error(apiErrorMessage(res.error, t("The plugin could not be added.")));
      setExternal({ manifest: "", baseUrl: "", token: "" });
      setNotice(`${manifestOf(res.data).name} is added and running.`);
      await loadPlugins();
    });

  const approve = () =>
    run(async () => {
      const request = approval();
      if (!request) return;
      const result = await client.POST("/api/v1/plugin-host/plugins/{id}/approve", {
        params: { path: { id: request.id } },
        body: { version: request.version },
      });
      if (!result.data) throw new Error(apiErrorMessage(result.error, t("The approval failed.")));
      setApproval(null);
      setNotice(`${result.data.id} ${result.data.version} is approved and running.`);
      await loadPlugins();
    });

  const update = (id: string, body: components["schemas"]["UpdatePluginOptions"]) =>
    run(async () => {
      const result = await client.PATCH("/api/v1/plugin-host/plugins/{id}", {
        params: { path: { id } },
        body,
      });
      if (!result.data)
        throw new Error(apiErrorMessage(result.error, t("The change was not saved.")));
      await loadPlugins();
    });

  const rollback = (id: string) =>
    run(async () => {
      const result = await client.POST("/api/v1/plugin-host/plugins/{id}/rollback", {
        params: { path: { id } },
      });
      if (!result.data) throw new Error(apiErrorMessage(result.error, t("The rollback failed.")));
      setNotice(`${result.data.id} is back on ${result.data.version}.`);
      await loadPlugins();
    });

  const testMessage = (id: string) =>
    run(async () => {
      const result = await client.POST("/api/v1/plugin-host/plugins/{id}/test-message", {
        params: { path: { id } },
      });
      if (result.error)
        throw new Error(apiErrorMessage(result.error, t("The test message was not sent.")));
      setNotice(t("The test message is sent."));
    });

  const remove = (p: Installed) =>
    run(async () => {
      if (!window.confirm(`Remove ${manifestOf(p).name} and its settings?`)) return;
      const result = await client.DELETE("/api/v1/plugin-host/plugins/{id}", {
        params: { path: { id: manifestOf(p).id } },
      });
      if (result.error)
        throw new Error(apiErrorMessage(result.error, t("The plugin was not removed.")));
      await loadPlugins();
    });

  const saveRepositories = (list: Repository[]) =>
    run(async () => {
      const result = await client.PUT("/api/v1/plugin-host/repositories", { body: list });
      if (!result.data)
        throw new Error(apiErrorMessage(result.error, t("The repositories were not saved.")));
      setRepositories(result.data);
      setNewRepository("");
    });

  const statusBadge = (p: Installed) => {
    const health = healthOf(p);
    if (p.pending) return <Badge variant="warning">{t("Waiting for approval")}</Badge>;
    if (!p.enabled) return <Badge>{t("Off")}</Badge>;
    if (health?.pausedUntilMs && health.pausedUntilMs > Date.now())
      return <Badge variant="danger">{t("Paused")}</Badge>;
    if (!p.loaded) return <Badge variant="warning">{t("Not loaded")}</Badge>;
    return <Badge variant="success">{t("Running")}</Badge>;
  };

  return (
    <div class="mbl-page">
      <h1>{t("Plugins")}</h1>
      <p style={{ color: "var(--text-secondary)", "max-width": "70ch" }}>
        {t(
          "Plugins add metadata, ratings, subtitles and online sources. They run isolated and can only reach the web addresses you approve.",
        )}
      </p>

      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger, #f87171)" }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status">{notice()}</p>
      </Show>

      <SegmentedControl
        ariaLabel={t("Plugins")}
        value={tab()}
        onChange={(value) => {
          setTab(value);
          if (value === "catalog" && !catalog()) run(() => loadCatalog(false));
        }}
        options={[
          { value: "installed", label: t("Installed") },
          { value: "catalog", label: t("Catalogue") },
          { value: "repositories", label: t("Repositories") },
          { value: "sources", label: t("Online sources") },
        ]}
      />

      <Show when={tab() === "sources"}>
        <p class="mbl-help">
          {t("Online sources built into MBL, and how WebTV searches the web for episodes.")}
        </p>
        <WebTvSetupGuide />
        <BuiltInSources />
      </Show>

      <Show when={tab() === "installed"}>
        <section
          class="mbl-card-section"
          aria-label={t("Installed")}
          style={{ display: "grid", gap: "12px" }}
        >
          <YoutubeCard onChanged={() => void run(loadPlugins)} />
          <SearxngCard />
          <Row gap={2} wrap>
            <Button variant="secondary" disabled={busy()} onClick={() => fileInput?.click()}>
              {t("Install from file…")}
            </Button>
            <input
              ref={fileInput}
              type="file"
              accept=".zip,application/zip"
              style={{ display: "none" }}
              onChange={(e) => {
                const file = e.currentTarget.files?.[0];
                e.currentTarget.value = "";
                if (file) upload(file);
              }}
            />
          </Row>
          <details>
            <summary>{t("Add an external plugin…")}</summary>
            <form
              style={{ display: "grid", gap: "8px", "max-width": "70ch", "margin-top": "8px" }}
              onSubmit={(e) => {
                e.preventDefault();
                addExternal();
              }}
            >
              <p style={{ color: "var(--text-secondary)", margin: 0 }}>
                {t(
                  "An external plugin runs as its own service, for example in a container. Paste its mbl-plugin.toml, its address and the token you gave it. Adding it approves what the manifest asks for.",
                )}
              </p>
              <label for="external-manifest">{t("Manifest (mbl-plugin.toml)")}</label>
              <textarea
                id="external-manifest"
                required
                rows={8}
                spellcheck={false}
                value={external().manifest}
                onInput={(e) => setExternal({ ...external(), manifest: e.currentTarget.value })}
                style={{ "font-family": "monospace" }}
              />
              <label for="external-url">{t("Address")}</label>
              <input
                id="external-url"
                type="url"
                required
                placeholder="http://127.0.0.1:8790"
                value={external().baseUrl}
                onInput={(e) => setExternal({ ...external(), baseUrl: e.currentTarget.value })}
              />
              <label for="external-token">{t("Token")}</label>
              <input
                id="external-token"
                type="password"
                required
                autocomplete="off"
                value={external().token}
                onInput={(e) => setExternal({ ...external(), token: e.currentTarget.value })}
              />
              <div>
                <Button type="submit" disabled={busy()}>
                  {t("Add plugin")}
                </Button>
              </div>
            </form>
          </details>
          <Show when={plugins().length === 0 && !busy()}>
            <p style={{ color: "var(--text-secondary)" }}>
              {t("No plugins are installed. Add a repository or install a plugin file.")}
            </p>
          </Show>
          <For each={plugins()}>
            {(p) => {
              const m = () => manifestOf(p);
              const health = () => healthOf(p);
              return (
                <article class="mbl-card" style={{ display: "grid", gap: "8px", padding: "16px" }}>
                  <div
                    style={{
                      display: "flex",
                      "justify-content": "space-between",
                      gap: "8px",
                      "flex-wrap": "wrap",
                    }}
                  >
                    <div>
                      <strong>{m().name}</strong>{" "}
                      <span
                        style={{ color: "var(--text-secondary)" }}
                      >{`${m().version} · ${m().id}`}</span>
                    </div>
                    {statusBadge(p)}
                  </div>
                  <Show when={m().description}>
                    <div>{m().description}</div>
                  </Show>
                  <div style={{ "font-size": "14px", color: "var(--text-secondary)" }}>
                    {`Can: ${m().capabilities.join(", ")}`}
                    <Show when={m().hosts.length > 0}>{` · Reaches: ${m().hosts.join(", ")}`}</Show>
                    <Show when={(m().extracts ?? []).length > 0}>
                      {` · Plays links from: ${(m().extracts ?? []).join(", ")}`}
                    </Show>
                    <Show
                      when={p.externalUrl}
                    >{` · External service: ${p.externalUrl ?? ""}`}</Show>
                    <Show when={p.managed}>
                      {" · "}
                      {t("Run by MBL: turn it on and off under YouTube above.")}
                    </Show>
                  </div>
                  <Show when={p.unusedCapabilities.length > 0}>
                    <div style={{ "font-size": "14px", color: "var(--text-secondary)" }}>
                      {t("Not used by MBL yet")}: {p.unusedCapabilities.join(", ")}
                    </div>
                  </Show>
                  <Show when={health()?.lastError}>
                    <div
                      style={{
                        "font-size": "14px",
                        color: "var(--warning, var(--text-secondary))",
                      }}
                    >
                      {`Last error: ${health()?.lastError ?? ""}`}
                    </div>
                  </Show>
                  <Show when={m().id === YTDLP_PLUGIN && p.externalUrl}>
                    <PluginUpdate onChanged={() => void run(loadPlugins)} />
                  </Show>
                  <Show when={p.pending}>
                    {(pending) => (
                      <div>
                        <Button
                          size="sm"
                          onClick={() =>
                            setApproval({
                              id: m().id,
                              name: m().name,
                              version: pending().version,
                              capabilities: pending().capabilities,
                              hosts: pending().hosts,
                              extracts: pending().extracts,
                              unusedCapabilities: pending().unusedCapabilities,
                            })
                          }
                        >
                          {`Review version ${pending().version}`}
                        </Button>
                      </div>
                    )}
                  </Show>
                  <div
                    style={{
                      display: "flex",
                      gap: "12px",
                      "flex-wrap": "wrap",
                      "align-items": "center",
                    }}
                  >
                    <Show when={p.approved && !p.managed}>
                      <Switch
                        label={t("On")}
                        checked={p.enabled}
                        disabled={busy()}
                        onChange={(on) => update(m().id, { enabled: on })}
                      />
                      <Show when={!p.externalUrl}>
                        <Switch
                          label={t("Update automatically")}
                          checked={p.autoUpdate}
                          disabled={busy()}
                          onChange={(on) => update(m().id, { autoUpdate: on })}
                        />
                      </Show>
                    </Show>
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={busy()}
                      onClick={() => setSettingsFor(p)}
                    >
                      {t("Settings")}
                    </Button>
                    <Show when={p.loaded && m().capabilities.includes("notify")}>
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={busy()}
                        onClick={() => testMessage(m().id)}
                      >
                        {t("Send a test message")}
                      </Button>
                    </Show>
                    <Show when={p.previousVersion}>
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busy()}
                        onClick={() => rollback(m().id)}
                      >
                        {`Back to ${p.previousVersion ?? ""}`}
                      </Button>
                    </Show>
                    <Show when={!p.managed}>
                      <Button
                        size="sm"
                        variant="danger"
                        disabled={busy()}
                        onClick={() => remove(p)}
                      >
                        {t("Remove")}
                      </Button>
                    </Show>
                  </div>
                </article>
              );
            }}
          </For>
        </section>
      </Show>

      <Show when={tab() === "catalog"}>
        <section
          class="mbl-card-section"
          aria-label={t("Catalogue")}
          style={{ display: "grid", gap: "12px" }}
        >
          <div>
            <Button
              variant="secondary"
              disabled={busy()}
              onClick={() => run(() => loadCatalog(true))}
            >
              {t("Check for updates")}
            </Button>
          </div>
          <Show when={repositories().length === 0}>
            <p style={{ color: "var(--text-secondary)" }}>
              {t("Add a repository to see its plugins.")}
            </p>
          </Show>
          <For each={catalog()?.errors ?? []}>
            {(e) => (
              <p
                style={{ color: "var(--warning, var(--text-secondary))" }}
              >{`${e.repository}: ${e.error}`}</p>
            )}
          </For>
          <For each={catalog()?.entries ?? []}>
            {(entry) => (
              <article class="mbl-card" style={{ display: "grid", gap: "6px", padding: "16px" }}>
                <div
                  style={{
                    display: "flex",
                    "justify-content": "space-between",
                    gap: "8px",
                    "flex-wrap": "wrap",
                  }}
                >
                  <strong>{entry.name}</strong>
                  <Show
                    when={entry.signed}
                    fallback={<Badge variant="warning">{t("Not signed")}</Badge>}
                  >
                    <Badge variant="success">{t("Signed")}</Badge>
                  </Show>
                </div>
                <Show when={entry.description}>
                  <div>{entry.description}</div>
                </Show>
                <div style={{ "font-size": "14px", color: "var(--text-secondary)" }}>
                  {`${entry.repositoryName} · ${entry.id} · newest ${entry.latest}`}
                  <Show when={entry.installed}>{` · installed ${entry.installed ?? ""}`}</Show>
                </div>
                <div>
                  <Show
                    when={!entry.installed || entry.updateAvailable}
                    fallback={<span>{t("Up to date")}</span>}
                  >
                    <Button
                      size="sm"
                      disabled={busy()}
                      onClick={() => install(entry.repository, entry.id)}
                    >
                      {entry.installed ? `Update to ${entry.latest}` : t("Install")}
                    </Button>
                  </Show>
                </div>
              </article>
            )}
          </For>
        </section>
      </Show>

      <Show when={tab() === "repositories"}>
        <section
          class="mbl-card-section"
          aria-label={t("Repositories")}
          style={{ display: "grid", gap: "12px" }}
        >
          <p style={{ color: "var(--text-secondary)", "max-width": "70ch" }}>
            {t(
              "A repository is a list of plugins at an https address. Only add repositories you trust; signed repositories prove that packages come from their owner.",
            )}
          </p>
          <For each={repositories()}>
            {(repo) => (
              <div
                style={{
                  display: "flex",
                  gap: "8px",
                  "align-items": "center",
                  "flex-wrap": "wrap",
                }}
              >
                <code style={{ "word-break": "break-all" }}>{repo.url}</code>
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={busy()}
                  onClick={() => saveRepositories(repositories().filter((r) => r.url !== repo.url))}
                >
                  {t("Remove")}
                </Button>
              </div>
            )}
          </For>
          <form
            style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}
            onSubmit={(e) => {
              e.preventDefault();
              const url = newRepository().trim();
              if (url) saveRepositories([...repositories(), { url }]);
            }}
          >
            <input
              type="url"
              inputmode="url"
              placeholder="https://example.com/mbl-plugins/manifest.json"
              aria-label={t("Repository address")}
              value={newRepository()}
              onInput={(e) => setNewRepository(e.currentTarget.value)}
              style={{ flex: "1 1 260px", "min-width": "0" }}
            />
            <Button type="submit" disabled={busy() || !newRepository().trim()}>
              {t("Add repository")}
            </Button>
          </form>
        </section>
      </Show>

      <Dialog
        open={approval() !== null}
        onOpenChange={(open) => !open && setApproval(null)}
        title={`Approve ${approval()?.name ?? ""} ${approval()?.version ?? ""}?`}
      >
        <div style={{ display: "grid", gap: "12px" }}>
          <p>{t("The plugin asks for the following. It cannot do anything else.")}</p>
          <div>
            <strong>{t("Features")}</strong>
            <ul>
              <For each={approval()?.capabilities ?? []}>
                {(c) => (
                  <li>
                    <code>{c}</code>
                    <Show when={approval()?.unusedCapabilities.includes(c)}>
                      {" "}
                      <Badge variant="warning">{t("Not used by MBL yet")}</Badge>
                    </Show>
                  </li>
                )}
              </For>
            </ul>
          </div>
          <div>
            <strong>{t("Web addresses it may contact")}</strong>
            <Show when={(approval()?.hosts.length ?? 0) > 0} fallback={<p>{t("None.")}</p>}>
              <ul>
                <For each={approval()?.hosts ?? []}>
                  {(h) => (
                    <li>
                      <code>{h}</code>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </div>
          <Show when={(approval()?.extracts.length ?? 0) > 0}>
            <div>
              <strong>{t("Sites whose links it turns into streams")}</strong>
              <ul>
                <For each={approval()?.extracts ?? []}>
                  {(h) => (
                    <li>
                      <code>{h}</code>
                    </li>
                  )}
                </For>
              </ul>
            </div>
          </Show>
          <Row gap={2} justify="flex-end">
            <Button variant="ghost" onClick={() => setApproval(null)}>
              {t("Not now")}
            </Button>
            <Button disabled={busy()} onClick={approve}>
              {t("Approve and start")}
            </Button>
          </Row>
        </div>
      </Dialog>

      <Dialog
        open={settingsFor() !== null}
        onOpenChange={(open) => !open && setSettingsFor(null)}
        title={`Settings for ${settingsFor() ? manifestOf(settingsFor() as Installed).name : ""}`}
      >
        <Show when={settingsFor()}>
          {(p) => (
            <PluginSettingsForm
              schema={manifestOf(p()).settings}
              values={(p().settings ?? {}) as Record<string, unknown>}
              onSave={async (changes) => {
                const result = await client.PATCH("/api/v1/plugin-host/plugins/{id}", {
                  params: { path: { id: manifestOf(p()).id } },
                  body: { settings: changes as never },
                });
                if (!result.data) {
                  setError(apiErrorMessage(result.error, t("The settings were not saved.")));
                  return;
                }
                setSettingsFor(result.data);
                await loadPlugins();
              }}
            />
          )}
        </Show>
      </Dialog>
    </div>
  );
}
