import { createSignal } from "solid-js";
import CastReceiverSettings from "../../components/CastReceiverSettings";
import DlnaSettings from "../../components/DlnaSettings";
import LinkedServersSettings from "../../components/LinkedServersSettings";
import SettingsSections from "../../components/SettingsSections";
import TailscaleFunnel from "../../components/TailscaleFunnel";
import TailscaleSetup from "../../components/TailscaleSetup";
import TlsSettings from "../../components/TlsSettings";
import { useI18n } from "../../i18n";
import RemoteAccess from "./RemoteAccess";

/** How MBL is reached: from away, over HTTPS, from other MBL servers and from TVs at home. */
export default function Network() {
  const { t } = useI18n();
  const [tailscale, setTailscale] = createSignal("");
  return (
    <SettingsSections
      title="Network & remote access"
      intro="How MBL is reached away from home and on the home network, and how its connections are secured."
      label="Network groups"
      sections={[
        {
          id: "remote",
          label: "Remote access",
          icon: "remote",
          description: "Reaching MBL away from home, Tailscale, bandwidth and a reachability test.",
          content: () => (
            <>
              <RemoteAccess embedded />
              <TailscaleSetup onStep={setTailscale} />
              <TailscaleFunnel step={tailscale()} />
            </>
          ),
        },
        {
          id: "https",
          label: "HTTPS",
          icon: "settings",
          description: "Certificates from the local CA, Tailscale or Let's Encrypt.",
          content: () => <TlsSettings />,
        },
        {
          id: "servers",
          label: "Linked servers",
          icon: "workers",
          description: "Other MBL servers whose players and titles can be used from here.",
          content: () => <LinkedServersSettings />,
        },
        {
          id: "devices",
          label: "TVs & Cast",
          icon: "livetv",
          description: "DLNA for TVs on the home network and the Google Cast receiver.",
          content: () => (
            <>
              <DlnaSettings />
              <section class="mbl-card-section">
                <h2>{t("Google Cast receiver")}</h2>
                <CastReceiverSettings />
              </section>
            </>
          ),
        },
      ]}
    />
  );
}
