import { createSignal, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { LINUX_COMMAND, needsInstall } from "./TailscaleSetup";
import { StatusPill } from "./ui";
import { Command } from "./WebTvSetupGuide";

/** What has to be in place before MBL can fetch a certificate from Tailscale, and what is. */
export default function TailscaleHttpsHelp() {
  const { t } = useI18n();
  const [setup, setSetup] = createSignal<components["schemas"]["TailscaleSetup"]>();
  const load = async () => {
    const res = await client.GET("/api/v1/system/tailscale").catch(() => undefined);
    if (res?.data?.step) setSetup(res.data);
  };
  const connected = () => setup()?.step === "running";
  const ready = () => connected() && !!setup()?.httpsAllowed;
  onMount(() => {
    void load();
    // The rest happens in a terminal and on Tailscale's website.
    const timer = setInterval(() => {
      if (!document.hidden && setup() && !ready()) void load();
    }, 5000);
    onCleanup(() => clearInterval(timer));
  });
  const state = (on: boolean, name?: string) => (
    <Show when={setup()}>
      {" "}
      <StatusPill tone={on ? "ok" : "neutral"}>
        {name ? `${name}: ` : ""}
        {on ? t("On") : t("Off")}
      </StatusPill>
    </Show>
  );
  return (
    <details style={{ "margin-bottom": "12px" }} open={!!setup() && !ready()}>
      <summary>{t("Help me set up Tailscale HTTPS")}</summary>
      <ol style={{ display: "grid", gap: "10px" }}>
        <li>
          {t("Tailscale has to be connected on this server:")}{" "}
          <a href="/admin/network">
            {[
              t("Administration"),
              t("Network & remote access"),
              t("Remote access"),
              "Tailscale",
            ].join(" → ")}
          </a>
          {state(connected())}
          <Show when={needsInstall(setup())}>
            <p>{t("Open a terminal there and paste this line once:")}</p>
            <Command text={LINUX_COMMAND} />
          </Show>
        </li>
        <li>
          {t(
            "Turn on MagicDNS and HTTPS certificates on Tailscale's website, not in the Tailscale app. They apply to your whole Tailscale network.",
          )}{" "}
          <a href="https://login.tailscale.com/admin/dns" target="_blank" rel="noopener noreferrer">
            {t("Open Tailscale DNS settings")}
          </a>
          <Show when={connected()}>
            {state(!!setup()?.magicDns, "MagicDNS")}
            {state(!!setup()?.httpsAllowed, "HTTPS")}
          </Show>
        </li>
        <li>{t("Return here and select Fetch Tailscale Certificate.")}</li>
        <li>
          {t(
            "Enable the HTTPS listener below and open MBL using its full ts.net name and HTTPS port.",
          )}
        </li>
      </ol>
      <p>
        {t(
          "Clients must be able to reach the Tailscale address. For a Nest Hub or Chromecast without Tailscale, use a public hostname that the receiver can reach.",
        )}
      </p>
    </details>
  );
}
