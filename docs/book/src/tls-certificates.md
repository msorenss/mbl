# HTTPS, TLS & Certificate Management

MBL has its own HTTPS listener and looks after its certificates. Set it up under **Administration → Network & remote access → HTTPS**, or over the REST API (`/api/v1/system/tls`).

HTTPS runs beside HTTP (ports `8443` and `8420` unless you change them). A new or renewed certificate is used without restarting the server.

Getting a certificate does not turn HTTPS on by itself: tick **Enable HTTPS listener** as well.

---

## Certificate Modes

There are three kinds of certificate:

### Mode 1: MBL Local CA (Private LAN & Hostnames)

For private home networks accessing MBL via LAN IP (e.g., `192.168.1.10`) or mDNS hostname (e.g., `raspberrypi.local`, `mbl.local`).

1. **How it works:**
   - MBL acts as its own Certificate Authority, generating a 10-year root certificate (**MBL Local CA**) and a 1-year server certificate.
   - The server certificate automatically includes Subject Alternative Names (SANs) for all local LAN IP addresses, machine hostnames, `localhost`, and `127.0.0.1`.
2. **Download Root CA:**
   - Press **Generate local certificate**, then download the root certificate on the same page, or fetch it from `GET /api/v1/system/tls/ca.pem`.
3. **Client Installation (One-time trust):**
   - **Linux / Raspberry Pi OS:**
     ```bash
     sudo cp mbl-local-ca.crt /usr/local/share/ca-certificates/
     sudo update-ca-certificates
     ```
     In Google Chrome or Chromium, navigate to `chrome://certificate-manager` -> **Local certificates** -> ensure operating system certificates are enabled, or import `mbl-local-ca.crt` under **Customised**.
   - **Windows:**
     Double-click `mbl-local-ca.crt` -> **Install Certificate** -> Choose **Local Machine** (or Current User) -> Select **Place all certificates in the following store** -> Click **Browse** and choose **Trusted Root Certification Authorities** -> Complete wizard.
   - **macOS:**
     Double-click `mbl-local-ca.crt` to open **Keychain Access** -> Move to **System** keychain -> Double-click certificate -> Expand **Trust** -> Set **When using this certificate** to **Always Trust**.
   - **iOS / iPadOS:**
     AirDrop or download `mbl-local-ca.crt` -> Install Profile in **Settings** -> Go to **Settings -> General -> About -> Certificate Trust Settings** -> Enable full trust for MBL Local CA.
   - **Android:**
     Settings -> **Security** -> **More security settings** -> **Encryption & credentials** -> **Install a certificate** -> **CA certificate** -> Select `mbl-local-ca.crt`.

---

### Mode 2: Tailscale HTTPS (`*.ts.net`)

Two things have to be in place, and **Help me set up Tailscale HTTPS** on the page shows which are:

- Tailscale is connected on the server: **Administration → Network & remote access → Remote access → Tailscale**.
- **MagicDNS** and **HTTPS Certificates** are on under [DNS](https://login.tailscale.com/admin/dns) on Tailscale's website. They are not in the Tailscale app, and apply to the whole Tailscale network.

1. **How it works:**
   - MBL communicates directly with the local Tailscale daemon (`tailscaled`) via its LocalAPI Unix socket or Windows named pipe.
   - **Fetch Tailscale certificate** gets a trusted Let's Encrypt certificate for the node's Tailscale domain (e.g. `your-node.tailnet-xyz.ts.net`).
2. **Benefits:**
   - A publicly trusted Let's Encrypt certificate without opening any ports on your router or firewall.
   - Automatically trusted on all phones, laptops, and tablets connected to your Tailnet without installing custom CA root certificates.

---

### Mode 3: Let's Encrypt or your own certificate

For a public domain name that points to your home, for example through dynamic DNS.

**A certificate you already have** (from Certbot, a reverse proxy or a company): open **Import an existing certificate instead**,
paste the PEM certificate chain and the unencrypted private key, and press **Import and Activate Certificate**. MBL
does not renew imported certificates; import the new one when it changes.

**Requesting the certificate from MBL.** Under **Administration → Network & remote access → HTTPS → Let's Encrypt**, enter
the public name, accept the subscriber agreement and choose how Let's Encrypt checks the name:

- **Port 80 forwarded to 8081** (HTTP-01): forward the router's external TCP port 80 to the MBL
  server's port 8081 and keep it forwarded for renewals.
- **DuckDNS (no open port)** (DNS-01): for names ending in `.duckdns.org`, including names
  under your own DuckDNS name such as `mbl.yourname.duckdns.org`. Paste the token from your
  account page on duckdns.org. MBL puts Let's Encrypt's code in your DuckDNS TXT record, waits
  30 seconds, lets Let's Encrypt look, and clears the record again. No port has to be
  forwarded, and nothing else (for example Traefik) needs port 80. The token is stored for
  renewals and never shown again; leave the field empty to keep it.

MBL renews the certificate 30 days before it expires in the same way. With DuckDNS, your
phones and computers at home still need to reach the name: either a router that loops the
public address back (NAT loopback), or a local DNS entry (for example a rewrite in AdGuard Home
or Pi-hole) that points the name at the server's LAN address. Away from home, forward the
HTTPS port (8443 by default) to the server.

**Dynamic DNS names that cannot get a certificate.** Before it issues a certificate, Let's
Encrypt looks up the name's CAA record. If the DNS provider's name servers refuse that query,
Let's Encrypt stops with "SERVFAIL looking up CAA", whatever your port forwarding looks like.
TP-Link's `tplinkdns.com` names do this, so they cannot get a Let's Encrypt certificate. Use a
dynamic DNS service that answers CAA queries (for example DuckDNS or Dynu), your own domain with
an A record, a Tailscale certificate (Mode 2) or the local CA (Mode 1).

**Windows:** Let's Encrypt reaches MBL on TCP 8081 (forward the router's external port 80 there).
The MSI opens that port from 1.8.1. Older installs need the firewall rule from the Windows
installation chapter.

---

## Client Compatibility: Chromecast & Local CAs

> [!NOTE]
> **Google Chromecast Hardware Root Store:**
> Google Cast devices (Chromecast with Google TV, Nest Hub, Cast-enabled smart TVs) run proprietary Google firmware with a fixed root certificate store that does **not** allow importing custom local root CAs.
> 
> MBL handles this automatically: when you cast from an HTTPS session (`https://192.168.x.x:8443`), MBL routes the media stream to the Chromecast using HTTP on the LAN port (`http://192.168.x.x:8420`). The web app and API remain securely encrypted over HTTPS while the Chromecast plays smoothly without SSL handshake errors.

---

## Why use HTTPS at home?

Browsers keep some features for pages opened over HTTPS (or on `localhost`):

1. **The microphone**, for singing with a phone in a karaoke room and for **Talk** in the chats.
2. **Installing MBL as an app** from the browser. The app still needs the server; it does not work offline.
3. **Notices** sent to the browser or phone (web push).
4. **Privacy:** passwords and what you watch cannot be read by others on the same network.
