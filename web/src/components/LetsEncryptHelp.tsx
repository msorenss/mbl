import { For, Show } from "solid-js";

/** What a Let's Encrypt certificate needs, what does not work, and what comes after it,
 * for the verification chosen in the form. */
export default function LetsEncryptHelp(props: { challenge: "http" | "duckdns"; port: number }) {
  const needs = () =>
    props.challenge === "duckdns"
      ? [
          "A name ending in .duckdns.org: your DuckDNS name or a name under it, such as mbl.yourname.duckdns.org.",
          "The token from your account page on duckdns.org. It is saved for renewals and never shown again.",
          "No port forwarding for the certificate, so it also works behind CGNAT.",
        ]
      : [
          "The name points at your home's public IP address.",
          "The router forwards external TCP port 80 to this server's port 8081, and keeps doing so for renewals.",
          "The server firewall lets TCP port 8081 in.",
        ];
  const fails = () =>
    props.challenge === "duckdns"
      ? [
          "Names that are not DuckDNS names: choose port 80 verification for those.",
          "Another program verifying the same DuckDNS name at the same moment (for example Traefik): DuckDNS keeps one TXT record per name. Try again a little later.",
        ]
      : [
          "Names whose DNS provider refuses CAA lookups, such as TP-Link's tplinkdns.com.",
          "CGNAT (no public IP address of your own) or an internet provider that blocks port 80.",
          "Port 80 taken by a reverse proxy (Traefik, Nginx, Caddy) unless it sends /.well-known/acme-challenge/ to port 8081. Otherwise choose DuckDNS.",
          "An IPv6 (AAAA) record for the name that does not reach this server.",
        ];
  const after = () => [
    "At home: phones and computers must reach the name too. Either the router loops the public address back, or a local DNS entry (AdGuard Home, Pi-hole, the router) points the name at this server's LAN address.",
    `Away from home: forward the HTTPS port (${props.port}) to this server.`,
    "Chromecast: the receiver must reach the name from your Wi-Fi in the same way.",
    "MBL renews the certificate 30 days before it expires, the same way it was issued.",
  ];

  const list = (items: string[]) => (
    <ul style={{ margin: "4px 0 10px", "padding-left": "20px" }}>
      <For each={items}>{(item) => <li style={{ "margin-bottom": "3px" }}>{item}</li>}</For>
    </ul>
  );
  const heading = { "font-weight": "600", margin: "8px 0 0" } as const;

  return (
    <div
      class="mbl-letsencrypt-help"
      style={{
        border: "1px solid var(--border-subtle, rgba(127,127,127,0.3))",
        "border-radius": "10px",
        padding: "10px 14px",
        "margin-bottom": "12px",
        "font-size": "13px",
      }}
    >
      <p style={heading}>What you need</p>
      {list(needs())}
      <p style={heading}>What does not work</p>
      {list(fails())}
      <p style={heading}>After the certificate</p>
      {list(after())}
      <p style={{ margin: "0" }}>
        Without a public name, use Tailscale or MBL's local certificate instead.{" "}
        <Show
          when={props.challenge === "duckdns"}
          fallback={
            <a
              href="https://letsencrypt.org/docs/challenge-types/#http-01-challenge"
              target="_blank"
              rel="noopener noreferrer"
            >
              Open verification help
            </a>
          }
        >
          <a href="https://www.duckdns.org/" target="_blank" rel="noopener noreferrer">
            Open duckdns.org
          </a>
        </Show>
      </p>
    </div>
  );
}
