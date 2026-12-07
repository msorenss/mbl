import { createSignal, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import { useI18n } from "../i18n";
import { CERTIFICATION_COUNTRIES } from "../utils/certificationCountries";
import { Button } from "./ui/Button";

/** Regions TMDB (JustWatch) lists streaming services for, after the age-rating countries. */
const WATCH_REGIONS = [
  ...CERTIFICATION_COUNTRIES,
  "KR",
  "JP",
  "TW",
  "HK",
  "SG",
  "PH",
  "TH",
  "MY",
  "ID",
  "IN",
  "BE",
  "CH",
  "PL",
  "BR",
  "MX",
  "AR",
] as const;

/** Region options with names in the viewer's language; "" is automatic. */
export function watchRegionOptions(current: string, locale: string) {
  let names: Intl.DisplayNames | undefined;
  try {
    names = new Intl.DisplayNames([locale, "en"], { type: "region" });
  } catch {
    names = undefined;
  }
  const codes: string[] = [...WATCH_REGIONS];
  if (current && !codes.includes(current)) codes.push(current);
  return codes
    .map((code) => {
      const name = names?.of(code);
      return { code, label: name && name !== code ? `${name} (${code})` : code };
    })
    .sort((a, b) => a.label.localeCompare(b.label, locale));
}

export function OnlineProviderSettings() {
  const { t, locale } = useI18n();
  const [watchRegion, setWatchRegion] = createSignal("");
  const [provider, setProvider] = createSignal("auto");
  const [url, setUrl] = createSignal("");
  /** The Brave key as typed; `"<set>"` means a key is stored (the API never returns it). */
  const [braveKey, setBraveKey] = createSignal("");
  const [config, setConfig] = createSignal<{
    enabled: boolean;
    settings: Record<string, unknown>;
  }>();
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal("");
  let disposed = false;
  let abort = new AbortController();
  const deadline = setTimeout(() => abort.abort(), 10000);
  onCleanup(() => {
    disposed = true;
    clearTimeout(deadline);
    abort.abort();
  });
  onMount(async () => {
    try {
      const res = await client.GET("/api/v1/plugins/{id}", {
        params: { path: { id: "webdrama" } },
        signal: abort.signal,
      });
      if (disposed) return;
      if (!res.data) throw new Error(apiErrorMessage(res.error, t("onlineSearchError")));
      const settings = (res.data.settings || {}) as Record<string, unknown>;
      setConfig({ enabled: res.data.enabled, settings });
      setProvider(
        settings.searchProvider === "searxng" ||
          settings.searchProvider === "mwmbl" ||
          settings.searchProvider === "brave" ||
          settings.searchProvider === "duckduckgo"
          ? settings.searchProvider
          : "auto",
      );
      setUrl(typeof settings.searxngUrl === "string" ? settings.searxngUrl : "");
      setBraveKey(typeof settings.braveApiKey === "string" ? settings.braveApiKey : "");
      setWatchRegion(
        typeof settings.watchRegion === "string" ? settings.watchRegion.toUpperCase() : "",
      );
    } catch (error) {
      if (!disposed) setMessage(apiErrorMessage(error, t("onlineSearchError")));
    } finally {
      clearTimeout(deadline);
    }
  });
  const save = async () => {
    if (busy() || !config()) return;
    abort = new AbortController();
    setBusy(true);
    setMessage("");
    const timer = setTimeout(() => abort.abort(), 10000);
    try {
      const current = await client.GET("/api/v1/plugins/{id}", {
        params: { path: { id: "webdrama" } },
        signal: abort.signal,
      });
      if (disposed) return;
      if (!current.data) throw new Error(apiErrorMessage(current.error, t("onlineSearchError")));
      const res = await client.PATCH("/api/v1/plugins/{id}", {
        params: { path: { id: "webdrama" } },
        signal: abort.signal,
        body: {
          enabled: current.data.enabled,
          settings: {
            ...(current.data.settings as Record<string, unknown>),
            searchProvider: provider(),
            searxngUrl: url().trim(),
            braveApiKey: braveKey().trim(),
            watchRegion: watchRegion(),
          },
        },
      });
      if (disposed) return;
      if (!res.data) throw new Error(apiErrorMessage(res.error, t("onlineSearchError")));
      setMessage(t("onlineProviderSaved"));
    } catch (error) {
      if (!disposed) setMessage(apiErrorMessage(error, t("onlineSearchError")));
    } finally {
      clearTimeout(timer);
      if (!disposed) setBusy(false);
    }
  };
  return (
    <details>
      <summary>{t("onlineProviderSettings")}</summary>
      <p>{t("onlineProviderHelp")}</p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
        style={{ display: "flex", "flex-direction": "column", gap: "8px" }}
      >
        <label for="online-provider">{t("onlineProvider")}</label>
        <select
          id="online-provider"
          value={provider()}
          disabled={!config() || busy()}
          onChange={(e) => setProvider(e.currentTarget.value)}
        >
          <option value="auto">
            {t("Automatic (SearXNG on this server, otherwise DuckDuckGo)")}
          </option>
          <option value="duckduckgo">DuckDuckGo</option>
          <option value="brave">Brave Search API</option>
          <option value="mwmbl">Mwmbl</option>
          <option value="searxng">SearXNG</option>
        </select>
        <Show when={provider() === "auto" || provider() === "searxng"}>
          <label for="online-searx-url">{t("SearXNG address")}</label>
          <input
            id="online-searx-url"
            type="url"
            required={provider() === "searxng"}
            value={url()}
            disabled={busy()}
            onInput={(e) => setUrl(e.currentTarget.value)}
            placeholder="http://127.0.0.1:8888"
          />
        </Show>
        <Show when={provider() === "auto" || provider() === "brave"}>
          <label for="online-brave-key">{t("Brave Search API key")}</label>
          <input
            id="online-brave-key"
            type="password"
            autocomplete="off"
            required={provider() === "brave"}
            value={braveKey()}
            disabled={busy()}
            onFocus={(e) => {
              if (braveKey() === "<set>") e.currentTarget.select();
            }}
            onInput={(e) => setBraveKey(e.currentTarget.value)}
            placeholder={t("Optional")}
          />
          <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}>
            {t(
              "A key from api-dashboard.search.brave.com. Brave gives about 1,000 searches of credit a month (a card is needed); MBL makes about three per season. The key is never shown again.",
            )}
          </p>
        </Show>
        <label for="online-watch-region">{t("Region for “Available on”")}</label>
        <select
          id="online-watch-region"
          value={watchRegion()}
          disabled={!config() || busy()}
          onChange={(e) => setWatchRegion(e.currentTarget.value)}
        >
          <option value="">{t("Automatic (the server's age-rating country)")}</option>
          {watchRegionOptions(watchRegion(), locale()).map((o) => (
            <option value={o.code}>{o.label}</option>
          ))}
        </select>
        <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}>
          {t(
            "Which country's streaming services are listed for a show. Search again with refresh to see a change.",
          )}
        </p>
        <Button type="submit" disabled={!config() || busy()}>
          {t("onlineProviderSave")}
        </Button>
      </form>
      <Show when={message()}>
        <p role="status">{message()}</p>
      </Show>
    </details>
  );
}
