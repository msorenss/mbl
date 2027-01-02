import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import client from "../api/client";
import TlsSettings from "./TlsSettings";

vi.mock("../context/ToastContext", () => ({
  useToast: () => ({ showToast: vi.fn() }),
}));

let dispose: (() => void) | undefined;

function button(text: string) {
  const match = [...document.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === text,
  );
  if (!match) throw new Error(`Missing button: ${text}`);
  return match;
}

describe("TlsSettings", () => {
  beforeEach(() => {
    document.body.innerHTML = "";
    vi.spyOn(client, "GET").mockResolvedValue({
      data: {
        enabled: false,
        port: 8443,
        mode: "none",
        hostnames: [],
        caAvailable: false,
        hasCertificate: false,
        expiresAt: null,
        acmeEmail: null,
      },
      response: new Response(),
    } as never);
  });

  afterEach(() => {
    dispose?.();
    dispose = undefined;
    vi.restoreAllMocks();
  });

  it("renders Local CA, Tailscale, and Let's Encrypt tabs and issues Local CA certificate", async () => {
    const postSpy = vi.spyOn(client, "POST").mockResolvedValue({
      data: {
        enabled: false,
        port: 8443,
        mode: "local_ca",
        hostnames: ["192.168.68.147", "localhost"],
        caAvailable: true,
        hasCertificate: true,
        expiresAt: 1999999999,
        acmeEmail: null,
      },
      response: new Response(),
    } as never);

    dispose = render(() => createComponent(TlsSettings, {}), document.body);
    await Promise.resolve();

    expect(document.body.textContent).toContain("HTTPS & TLS certificates");
    expect(document.body.textContent).toContain("1. Local CA (LAN / IP)");
    expect(document.body.textContent).toContain("2. Tailscale (*.ts.net)");
    expect(document.body.textContent).toContain("3. Let's Encrypt (ACME)");

    const input = document.getElementById("tls-local-hosts") as HTMLInputElement;
    input.value = "192.168.68.147, localhost";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.form?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await Promise.resolve();

    expect(postSpy).toHaveBeenCalledWith("/api/v1/system/tls/local-ca", {
      body: { hostnames: ["192.168.68.147", "localhost"] },
    });
  });

  it("switches to Tailscale and Let's Encrypt tabs", async () => {
    dispose = render(() => createComponent(TlsSettings, {}), document.body);
    await Promise.resolve();

    button("2. Tailscale (*.ts.net)").click();
    expect(document.body.textContent).toContain("Fetch Tailscale Certificate");

    button("3. Let's Encrypt (ACME)").click();
    expect(document.body.textContent).toContain("Request certificate");
    expect(document.body.textContent).toContain("Import an existing certificate instead");
  });

  it("remembers the DuckDNS name and verification while another certificate is in use", async () => {
    vi.spyOn(client, "GET").mockResolvedValue({
      data: {
        enabled: true,
        port: 8443,
        mode: "tailscale",
        hostnames: ["mbl.example.ts.net"],
        caAvailable: false,
        hasCertificate: true,
        acmeDomain: "mbl.home.duckdns.org",
        challenge: "duckdns",
        duckdnsTokenSet: true,
      },
      response: new Response(),
    } as never);
    dispose = render(() => createComponent(TlsSettings, {}), document.body);
    await Promise.resolve();
    await Promise.resolve();

    button("3. Let's Encrypt (ACME)").click();
    const value = (id: string) => (document.getElementById(id) as HTMLInputElement).value;
    expect(value("tls-acme-domain")).toBe("mbl.home.duckdns.org");
    expect(value("tls-acme-challenge")).toBe("duckdns");
  });

  it("shows why the listener is not running and keeps edits during background refreshes", async () => {
    vi.useFakeTimers();
    try {
      const getSpy = vi.spyOn(client, "GET").mockResolvedValue({
        data: {
          enabled: true,
          port: 8443,
          mode: "local_ca",
          hostnames: ["mbl.lan"],
          caAvailable: true,
          hasCertificate: true,
          expiresAt: 1999999999,
          acmeEmail: null,
          jobState: "issuing",
          listenerError: "cannot listen on 0.0.0.0:8443: Address already in use",
        },
        response: new Response(),
      } as never);

      dispose = render(() => createComponent(TlsSettings, {}), document.body);
      await vi.advanceTimersByTimeAsync(0);

      const alert = [...document.querySelectorAll('[role="alert"]')].map((el) => el.textContent);
      expect(alert.join(" ")).toContain("Address already in use");

      const port = document.getElementById("tls-port") as HTMLInputElement;
      expect(port.value).toBe("8443");
      port.value = "9443";
      port.dispatchEvent(new Event("input", { bubbles: true }));

      const before = getSpy.mock.calls.length;
      await vi.advanceTimersByTimeAsync(3100);
      expect(getSpy.mock.calls.length).toBeGreaterThan(before);
      expect((document.getElementById("tls-port") as HTMLInputElement).value).toBe("9443");
    } finally {
      vi.useRealTimers();
    }
  });
});
