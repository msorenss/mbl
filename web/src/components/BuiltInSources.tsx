import { createSignal, For, onMount } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useToast } from "../context/ToastContext";
import { useI18n } from "../i18n";
import { OnlineProviderSettings } from "./OnlineProviderSettings";
import { Badge, Button } from "./ui";

type PluginManifest = components["schemas"]["PluginManifest"];

/**
 * The online sources built into MBL (WebDrama for WebTV), with WebTV's
 * search settings. They used to sit on the Live TV page; installable plugins are in the
 * other tabs of the Plugins page.
 */
export default function BuiltInSources() {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [plugins, setPlugins] = createSignal<PluginManifest[]>([]);
  const [busy, setBusy] = createSignal<string | null>(null);

  const load = async () => {
    const res = await client.GET("/api/v1/plugins");
    if (res.data) setPlugins(res.data);
    else showToast({ title: "Error", message: "Failed to load online sources", type: "error" });
  };

  onMount(() => void load());

  // The settings are read first and sent back, so turning a source off keeps them.
  const toggle = async (plugin: PluginManifest) => {
    setBusy(plugin.id);
    try {
      const current = await client.GET("/api/v1/plugins/{id}", {
        params: { path: { id: plugin.id } },
      });
      if (!current.data) throw new Error("Request failed");
      const enabled = plugin.enabled === false;
      const result = await client.PATCH("/api/v1/plugins/{id}", {
        params: { path: { id: plugin.id } },
        body: { enabled, settings: current.data.settings ?? {} },
      });
      if (result.error) throw new Error("Request failed");
      showToast({
        title: plugin.name,
        message: enabled ? t("Turned on") : t("Turned off"),
        type: "success",
      });
      await load();
    } catch {
      showToast({ title: "Error", message: "Failed to update plugin status", type: "error" });
    } finally {
      setBusy(null);
    }
  };

  return (
    <div style={{ display: "grid", gap: "20px" }}>
      <div class="mbl-link-cards">
        <For each={plugins()}>
          {(plugin) => (
            <section class="mbl-card-section" style={{ display: "grid", gap: "10px" }}>
              <div class="mbl-card-head">
                <h2>{plugin.name}</h2>
                <Badge variant={plugin.enabled !== false ? "success" : "default"}>
                  {plugin.enabled !== false ? t("On") : t("Off")}
                </Badge>
              </div>
              <p>{plugin.description}</p>
              <small style={{ color: "var(--text-muted)" }}>
                v{plugin.version} · {plugin.capabilities.join(", ")}
              </small>
              <div class="mbl-actions">
                <Button
                  variant="secondary"
                  disabled={busy() === plugin.id}
                  onClick={() => void toggle(plugin)}
                >
                  {plugin.enabled !== false ? t("Turn off") : t("Turn on")}
                </Button>
                <a class="mbl-button-link" href="/webtv">
                  {t("Open WebTV")}
                </a>
              </div>
            </section>
          )}
        </For>
      </div>
      <OnlineProviderSettings />
    </div>
  );
}
