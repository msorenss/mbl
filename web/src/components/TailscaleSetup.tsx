import {
  createEffect,
  createMemo,
  createResource,
  createSignal,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { Button, StatusPill } from "./ui";
import { Command } from "./WebTvSetupGuide";

type Setup = components["schemas"]["TailscaleSetup"];

// The restart waits until Tailscale answers, and fails when it cannot start.
export const LINUX_COMMAND =
  "curl -fsSL https://tailscale.com/install.sh | sudo sh && sudo systemctl restart tailscaled && sudo tailscale set --operator=mbl";

/** What `LINUX_COMMAND` can help with. */
export const needsInstall = (setup?: Setup) =>
  setup?.system === "linux" && ["install", "notAnswering", "otherRunning"].includes(setup.step);

/** An address as a QR code, with the address itself beside it. */
function QrCode(props: { text: string; label: string }) {
  const [image] = createResource(
    () => props.text,
    async (text) => {
      const res = await client
        .POST("/api/v1/qr", { body: { text }, parseAs: "blob" })
        .catch(() => undefined);
      return res?.data instanceof Blob ? URL.createObjectURL(res.data) : undefined;
    },
  );
  createEffect(() => {
    const url = image();
    if (url) onCleanup(() => URL.revokeObjectURL(url));
  });
  return (
    <Show when={image()}>
      {(src) => (
        <img
          src={src()}
          alt={props.label}
          width="180"
          height="180"
          style={{ background: "#fff", padding: "8px", "border-radius": "var(--radius-sm)" }}
        />
      )}
    </Show>
  );
}

/** Network page: Tailscale on the server, from installing it to the address for the phone. */
export default function TailscaleSetup(props: { onStep?: (step: string) => void }) {
  const { t } = useI18n();
  const [setup, setSetup] = createSignal<Setup>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");

  const load = async () => {
    const res = await client.GET("/api/v1/system/tailscale").catch(() => undefined);
    if (res?.data) setSetup(res.data);
  };
  const start = async () => {
    setBusy(true);
    setError("");
    const res = await client.POST("/api/v1/system/tailscale").catch(() => undefined);
    if (res?.data) setSetup(res.data);
    else setError(apiErrorMessage(res?.error, t("Could not start Tailscale.")));
    setBusy(false);
  };
  onMount(() => void load());
  const step = createMemo(() => setup()?.step);
  // The rest happens in an installer or on a phone: notice it without a press here.
  createEffect(
    on(step, (step) => {
      if (step) props.onStep?.(step);
      if (!step || step === "running") return;
      const timer = setInterval(() => {
        if (!document.hidden && !busy()) void load();
      }, 3000);
      onCleanup(() => clearInterval(timer));
    }),
  );
  const at = (name: Setup["step"]) => step() === name;

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "12px" }}>
      <div style={{ display: "flex", gap: "10px", "align-items": "center", "flex-wrap": "wrap" }}>
        <h2 style={{ margin: 0 }}>Tailscale</h2>
        <Show when={setup()}>
          <StatusPill tone={at("running") ? "ok" : "neutral"}>
            {at("running") ? t("On") : t("Off")}
          </StatusPill>
        </Show>
      </div>
      <p class="mbl-help">
        {t(
          "Reach MBL away from home through a private network between your own devices. No port has to be opened.",
        )}
      </p>
      <Show when={setup()} fallback={<p role="status">{t("Checking Tailscale…")}</p>}>
        {(s) => (
          <div
            aria-live="polite"
            style={{ display: "grid", gap: "12px", "justify-items": "start" }}
          >
            <Show when={at("install")}>
              <p style={{ margin: 0 }}>
                {t(
                  "Install Tailscale on the computer that runs MBL. This page notices when it is there.",
                )}
              </p>
              <Show
                when={s().system === "linux"}
                fallback={
                  <a
                    class="mbl-button-link"
                    href="https://tailscale.com/download"
                    target="_blank"
                    rel="noreferrer"
                  >
                    {t("Download Tailscale")}
                  </a>
                }
              >
                <p class="mbl-help">{t("Open a terminal there and paste this line once:")}</p>
                <Command text={LINUX_COMMAND} />
              </Show>
            </Show>
            <Show when={at("otherRunning")}>
              <p style={{ margin: 0 }}>
                {t(
                  "Another Tailscale already runs on this computer, probably in a container such as Docker, and two cannot run at the same time. Stop the other one, then paste this line in a terminal there:",
                )}
              </p>
              <Command text={LINUX_COMMAND} />
            </Show>
            <Show when={at("notAnswering")}>
              <p style={{ margin: 0 }}>
                {t(
                  "Tailscale is installed but does not answer. Restart the computer that runs MBL.",
                )}
              </p>
            </Show>
            <Show when={at("signIn")}>
              <Show
                when={s().authUrl}
                fallback={
                  <>
                    <p style={{ margin: 0 }}>
                      {t(
                        "Connect this server to your Tailscale account. MBL never sees your password.",
                      )}
                    </p>
                    <Button disabled={busy()} onClick={() => void start()}>
                      {busy() ? t("Connecting…") : t("Connect")}
                    </Button>
                  </>
                }
              >
                {(url) => (
                  <>
                    <p style={{ margin: 0 }}>
                      {t(
                        "Scan the code with your phone, or open the page, and approve this server.",
                      )}
                    </p>
                    <QrCode text={url()} label={t("QR code")} />
                    <a class="mbl-button-link" href={url()} target="_blank" rel="noreferrer">
                      {t("Open the sign-in page")}
                    </a>
                  </>
                )}
              </Show>
            </Show>
            <Show when={at("approve")}>
              <p style={{ margin: 0 }}>
                {t("An administrator of your Tailscale network has to approve this server.")}
              </p>
            </Show>
            <Show when={at("stopped")}>
              <p style={{ margin: 0 }}>{t("Tailscale is turned off on this server.")}</p>
              <Button disabled={busy()} onClick={() => void start()}>
                {t("Turn on Tailscale")}
              </Button>
            </Show>
            <Show when={at("starting")}>
              <p style={{ margin: 0 }}>{t("Tailscale is starting…")}</p>
            </Show>
            <Show when={at("running")}>
              <Show when={s().address}>
                {(address) => (
                  <>
                    <p style={{ margin: 0 }}>
                      {t(
                        "Install Tailscale on your phone, sign in with the same account, and open this address there:",
                      )}
                    </p>
                    <code class="mbl-code">{address()}</code>
                    <QrCode text={address()} label={t("QR code")} />
                  </>
                )}
              </Show>
              <Show when={s().stopsAtSignOut}>
                <p style={{ margin: 0 }}>
                  {t("Tailscale stops when nobody is signed in to Windows on this server.")}
                </p>
                <Button disabled={busy()} onClick={() => void start()}>
                  {t("Keep Tailscale running")}
                </Button>
              </Show>
              <Show when={!s().httpsAllowed}>
                <p class="mbl-help">
                  {s().magicDns
                    ? t(
                        "For HTTPS and Funnel, turn on HTTPS certificates in your Tailscale account. MagicDNS is already on.",
                      )
                    : t(
                        "For HTTPS and Funnel, turn on MagicDNS and HTTPS certificates in your Tailscale account.",
                      )}{" "}
                  <a href="https://login.tailscale.com/admin/dns" target="_blank" rel="noreferrer">
                    {t("Open Tailscale DNS settings")}
                  </a>
                </p>
              </Show>
            </Show>
          </div>
        )}
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0 }}>
          {error()}
        </p>
      </Show>
    </section>
  );
}
