# Single sign-on (OpenID Connect)

MBL can let people sign in with an account they already have at an **OpenID Connect**
provider: a self-hosted one such as Authentik, Authelia, Keycloak, Pocket ID or Kanidm, or
Google or Microsoft. The login page then shows a **Sign in with …** button next to the
password form.

Single sign-on is added to passwords; it does not replace them. Every account keeps its MBL
password, and the first administrator should keep theirs as a way back in.

> **How far this is tried:** signing in, linking, new accounts and administrators from a group are tested with real
> **Keycloak** (26.8) and **Pocket ID** (3.6) servers. The steps for the other providers follow their documentation
> and have not been tried with the real one yet. If something differs, please
> [tell us](https://github.com/msorenss/mbl/discussions).

This chapter is long because SSO setups usually fail on small details: an exact redirect
address, a slash at the end of the issuer, a group name written differently, or a reverse
proxy that changes what MBL thinks its own address is. Read sections 1–3 once, then follow
the section for your provider.

- [1. How it works](#1-how-it-works)
- [2. Before you start](#2-before-you-start)
- [3. The settings in MBL](#3-the-settings-in-mbl)
- [4. Authentik](#4-authentik)
- [5. Authelia](#5-authelia)
- [6. Keycloak](#6-keycloak)
- [7. Pocket ID](#7-pocket-id)
- [8. Kanidm](#8-kanidm)
- [9. Google](#9-google)
- [10. Microsoft Entra ID](#10-microsoft-entra-id)
- [11. Other providers](#11-other-providers)
- [12. Accounts: linking, new accounts, administrators](#12-accounts-linking-new-accounts-administrators)
- [13. Security notes](#13-security-notes)
- [14. Troubleshooting](#14-troubleshooting)

## 1. How it works

MBL uses the OpenID Connect **Authorization Code flow with PKCE**. One sign-in goes like this:

1. On the login page the person presses **Sign in with Authentik**.
2. MBL makes three random values for this one sign-in:
   - `state` identifies the sign-in. It is also stored in a short cookie (`mbl_oidc`, 10
     minutes) in that browser.
   - `nonce` goes into the ID token.
   - A PKCE verifier proves that whoever exchanges the code started the sign-in.

   MBL then sends the browser to the provider's authorization endpoint.
3. The person signs in at the provider, with the provider's own password and two-factor
   rules, and the provider sends the browser back to MBL's **redirect URI**:
   `https://<your MBL>/api/v1/auth/oidc/callback?code=…&state=…`.
4. MBL checks that the `state` matches the cookie, so the sign-in must finish in the browser
   that started it. Then MBL calls the provider's **token endpoint** directly, from the MBL
   server, with the code, the PKCE verifier and the client secret, and gets an **ID token**.
5. MBL checks the ID token:
   - the signature, against the provider's published keys (JWKS; RS256/384/512,
     PS256/384/512, ES256/384, EdDSA, or HS256 with the client secret);
   - the issuer;
   - the audience (your client ID);
   - expiry, with two minutes of clock slack;
   - the nonce.

   If the provider has a **userinfo endpoint**, MBL also reads it. Many providers put email
   and groups only there.
6. MBL finds the MBL account. In order, it uses:
   1. an account already linked to this provider account;
   2. an account with the same confirmed email, if you allow that;
   3. a new account from the invitation the sign-in started on;
   4. a new account, if you allow that.

   If none of these applies, the sign-in is refused.
7. The browser is sent to `/sso` with a one-time code (valid for 60 seconds) in the URL
   fragment, and trades it for an ordinary MBL session. No session token ever appears in a
   URL or in the provider's logs.

So two kinds of connection must work:

| From | To | What |
|---|---|---|
| The **browser** | The provider and MBL | The sign-in pages and the redirect back |
| The **MBL server** | The provider | `/.well-known/openid-configuration`, the token endpoint, the JWKS and userinfo |

The second row is the one people forget. If MBL runs in Docker, or on another machine than
the provider, the provider's public name must also resolve and be reachable **from the MBL
server**. If the provider uses a certificate from your own CA, the MBL server must trust that
CA too. See [Troubleshooting](#14-troubleshooting).

## 2. Before you start

### 2.1 Give MBL one fixed address

The redirect URI must match **exactly**, character for character, what you register at the
provider. MBL builds it from:

1. `server.public_url` in `mbl.toml`, when it is set;
2. otherwise, the address you opened MBL with. Then `http://192.168.1.20:8420`,
   `http://mbl.local:8420` and `https://mbl.example.com` each give a different redirect URI.

So set `public_url` to the one address people use:

```toml
[server]
public_url = "https://mbl.example.com"
```

Restart MBL afterwards. **Behind a reverse proxy that handles HTTPS (Traefik, Caddy, Nginx
Proxy Manager, Home Assistant…), `public_url` is required.** MBL does not trust
`X-Forwarded-Proto`, so without it MBL sees plain HTTP and builds `http://…/callback`. The
provider then refuses it as a mismatch, or, worse, you register the `http` address and the
cookie and redirect break.

The admin card shows the exact redirect URI MBL will use. Copy it from there:
**Administration → Server settings → Users & sign-in → Single sign-on → Redirect URI**.

### 2.2 HTTPS

Use HTTPS for MBL whenever people sign in from outside your home. OpenID Connect providers
require the redirect URI to be `https` (Google and Microsoft accept `http` only for
`localhost`). Authentik, Authelia and Keycloak accept `http`, and inside your home network that
works, but session cookies and codes then travel unencrypted. See
[HTTPS & TLS Certificates](tls-certificates.md) and
[Tailscale Funnel](remote-access.md#tailscale-funnel).

The **issuer** must be `https`. MBL accepts plain `http` only for an issuer on the home
network: a private or Tailscale address, `localhost`, or a name ending in `.local`, `.lan` or
`.home.arpa`.

### 2.3 Decide who may sign in

Choose one before you start; you can change it later:

- **Only people who already have an MBL account** (the default). Each person signs in with
  their password once and links the provider under **Account & security → Single sign-on**.
  This is the safest, and right for Google or Microsoft, where anyone with a Google account
  could otherwise get in.
- **Same email.** If someone's MBL account has a *confirmed* email address and the provider
  says the same address is *verified*, they are signed in to that account and it is linked.
- **Invitations** (recommended for Google and Microsoft). Make an invitation on the Users
  page as usual. Its page now also has **Join with *provider***: the person signs in at the
  provider and gets an MBL account with the invitation's libraries and age limit, linked
  to that provider account. The invitation is then used up. This works even with new
  accounts turned off, so only people you invited can join.
- **New accounts.** Anyone the provider lets through, and who is in an allowed group, gets an
  MBL account the first time. Combine this with **Allowed groups**, or with an access policy
  at the provider, unless you really mean everyone.

## 3. The settings in MBL

Open **Administration → Server settings → Users & sign-in → Single sign-on (OpenID Connect)**.
Choose your provider under **Add a provider** and press **Add**. Fill in the fields, then
**Test issuer** and **Save**.

| Field | What to enter |
|---|---|
| **Button name** | Shown as "Sign in with *name*" on the login page. |
| **Provider id** | A short fixed id (`authentik`, `google`). Links between provider accounts and MBL accounts are stored under it, so do not change it later. |
| **Issuer URL** | The provider's issuer, **exactly** as the provider prints it (see each provider below). MBL reads `<issuer>/.well-known/openid-configuration` and checks that the document names the same issuer. |
| **Client ID** | From the client/application you create at the provider. |
| **Client secret** | From the provider. It is stored on the server and never shown again (the field reads `••••••••`). Type a new one to replace it. Clear the field only for a *public* client: one without a secret, protected by PKCE alone, which most self-hosted providers support. |
| **Scopes** | Default `openid profile email`. Must contain `openid`. Add `groups` where a provider only sends groups when asked (Authelia, Pocket ID, Kanidm). |
| **Username claim** | Which claim new accounts take their username from. Default `preferred_username`. If that claim is missing, MBL uses the part of the email before `@`, then `name`, then the subject. Disallowed characters become `-`, and a taken name gets `-2`, `-3`… |
| **Groups claim** | Which claim holds the groups. Default `groups`. Dots reach into objects, e.g. `realm_access.roles` for Keycloak realm roles. A list or a space- or comma-separated string both work. |
| **Allowed groups** | Comma-separated. When set, only members of at least one of these groups may sign in; others are refused with "not in a group that may use MBL". Matching ignores upper and lower case. Empty: no group check. |
| **Administrator groups** | Comma-separated. When set, a member of one of these groups **is made an administrator, and everyone else is made a non-administrator, at every SSO sign-in**. See [12.4](#124-administrators-from-groups). Empty: SSO never changes who is an administrator. |
| **Sign in to the MBL account with the same confirmed email** | See [2.3](#23-decide-who-may-sign-in). |
| **Make an MBL account the first time someone signs in** | See [2.3](#23-decide-who-may-sign-in). |
| **Libraries for new accounts** | Which libraries new SSO accounts can see; nothing ticked means all. This only applies when the account is made: change it later per user on the Users page. |
| **Show on the sign-in page** | Turns the provider off without deleting it. |

**Test issuer** reads the discovery document and the keys and reports:

- the issuer the provider calls itself;
- the number of signing keys and their algorithms;
- whether PKCE is supported.

It also warns about:

- no signing keys;
- no PKCE;
- no userinfo endpoint.

The test does not sign anyone in. To check the whole flow, open MBL in a private window and
press the new button.

**Removing** a provider also removes every link to it. Those people keep their MBL accounts
and passwords.

## 4. Authentik

Written for Authentik 2024 and 2025. The names of menu items may differ slightly between
versions.

1. In the Authentik admin interface open **Applications → Applications** and choose
   **Create with provider** (in older versions: **Create with wizard**).
2. **Application:** name `MBL`, slug `mbl`. The slug becomes part of the issuer.
3. **Provider type:** **OAuth2/OpenID Provider**.
4. **Provider settings:**
   - **Authorization flow:** `default-provider-authorization-implicit-consent` (no consent
     screen) or the explicit one, as you like.
   - **Client type:** **Confidential**.
   - **Redirect URIs/Origins:** mode **Strict**, value: the redirect URI from MBL, e.g.
     `https://mbl.example.com/api/v1/auth/oidc/callback`.
   - **Signing key:** choose a key, e.g. **authentik Self-signed Certificate**. If you leave it
     empty, Authentik signs with HS256 and the client secret. MBL accepts that, but a key is
     better.
   - Note the **Client ID** and **Client Secret**.
   - Under **Advanced protocol settings**, the default scopes (`email`, `openid`, `profile`)
     are fine. Authentik's `profile` scope already includes a `groups` claim with the names
     of the person's groups.
5. Finish the wizard. Open the new provider: the **OpenID Configuration Issuer** shown there
   is your issuer, e.g. `https://auth.example.com/application/o/mbl/`. **Keep the slash at the
   end.** Authentik's tokens carry it. MBL accepts the issuer with or without the slash in the
   settings, but it compares the token's issuer with exactly what discovery reports.
6. Optional, to limit who may use MBL: open the application, **Policy / Group / User
   Bindings → Bind existing policy/group/user**, and bind a group such as `mbl-users`.
   Authentik then refuses everyone else before MBL is asked. Alternatively, put `mbl-users` in
   MBL's **Allowed groups**.

In MBL:

| Field | Value |
|---|---|
| Issuer URL | `https://auth.example.com/application/o/mbl/` |
| Client ID / secret | from step 4 |
| Scopes | `openid profile email` |
| Groups claim | `groups` |
| Administrator groups (optional) | e.g. `authentik Admins` or your own `mbl-admins` |

## 5. Authelia

Written for Authelia 4.38 and later. Authelia is configured in its YAML file. OpenID
Connect needs an HMAC secret and a signing key under `identity_providers.oidc` (see Authelia's
own guide for generating them). Then add a client:

1. Make a client secret and its hash:

   ```bash
   docker run --rm authelia/authelia:latest authelia crypto hash generate pbkdf2 --variant sha512 --random --random.length 72 --random.charset rfc3986
   ```

   It prints a **Random Password** (give that to MBL) and a **Digest** (`$pbkdf2-sha512$…`,
   which goes in Authelia's file).

2. Add the client to `configuration.yml`:

   ```yaml
   identity_providers:
     oidc:
       clients:
         - client_id: 'mbl'
           client_name: 'MBL'
           client_secret: '$pbkdf2-sha512$310000$…'   # the Digest
           public: false
           authorization_policy: 'two_factor'
           require_pkce: true
           pkce_challenge_method: 'S256'
           redirect_uris:
             - 'https://mbl.example.com/api/v1/auth/oidc/callback'
           scopes:
             - 'openid'
             - 'profile'
             - 'email'
             - 'groups'
           response_types:
             - 'code'
           grant_types:
             - 'authorization_code'
           token_endpoint_auth_method: 'client_secret_basic'
           consent_mode: 'implicit'   # optional: no consent screen
   ```

3. Restart Authelia and check its log for configuration errors.

4. To let only some users in, give the client an `authorization_policy` that uses Authelia's
   access control rules, or use MBL's **Allowed groups** with Authelia group names.

The **issuer** is Authelia's own address, e.g. `https://auth.example.com`, with no path.

Since 4.39, Authelia sends `email` and `groups` only from the userinfo endpoint unless you set
a claims policy. That is fine: MBL reads userinfo.

In MBL:

| Field | Value |
|---|---|
| Issuer URL | `https://auth.example.com` |
| Client ID | `mbl` |
| Client secret | the **Random Password** from step 1 (not the digest) |
| Scopes | `openid profile email groups` |
| Groups claim | `groups` |

## 6. Keycloak

Written for Keycloak 24 and later.

1. Choose the realm (not `master` for normal users), then **Clients → Create client**.
2. **General settings:** client type **OpenID Connect**, client ID `mbl`, name `MBL`.
3. **Capability config:**
   - **Client authentication:** **On** (a confidential client).
   - **Authentication flow:** tick **Standard flow** only. Turn **Direct access grants**
     off.
4. **Login settings:**
   - **Valid redirect URIs:** the redirect URI from MBL.
   - **Web origins:** `+` (allow the redirect URI's origin).
5. Save. On the **Credentials** tab, copy the **Client secret**.
6. Optional but recommended: in the client's **Advanced** tab set **Proof Key for Code
   Exchange Code Challenge Method** to `S256`. Keycloak then refuses any request without
   PKCE.
7. **Groups.** Keycloak does not send groups by default. Either:
   - **Groups:** **Client scopes → mbl-dedicated → Add mapper → By configuration → Group
     Membership**. Set **Token Claim Name** to `groups` and turn **Full group path** off (or
     enter groups as `/mbl-admins` in MBL). Leave **Add to ID token** and **Add to userinfo**
     on.
   - **Realm roles:** open **Client scopes → roles → Mappers → realm roles** and turn on **Add
     to userinfo**; without it Keycloak keeps the roles from MBL. Then set MBL's **Groups
     claim** to `realm_access.roles`.

The **issuer** is `https://keycloak.example.com/realms/<realm>`. On Keycloak versions before
17 it is `…/auth/realms/<realm>`.

In MBL:

| Field | Value |
|---|---|
| Issuer URL | `https://keycloak.example.com/realms/home` |
| Client ID / secret | from steps 2 and 5 |
| Scopes | `openid profile email` |
| Groups claim | `groups` (mapper) or `realm_access.roles` (roles) |

## 7. Pocket ID

Pocket ID signs in with passkeys only, which pairs well with MBL.

1. In Pocket ID open **Administration → OIDC Clients → Add OIDC Client**.
2. **Name:** `MBL`. **Callback URLs:** the redirect URI from MBL. Leave **Public client**
   off (MBL keeps a secret). PKCE can be on; MBL always sends it. If MBL's address begins
   with `http://`, Pocket ID refuses it unless it runs with
   `ALLOW_INSECURE_CALLBACK_URLS=true`.
3. Save and copy the **Client ID** and **Client secret**. The secret is shown only once.
4. Optional: under **Allowed user groups**, pick the groups that may use MBL.

The **issuer** is Pocket ID's own address, e.g. `https://id.example.com`.

In MBL:

| Field | Value |
|---|---|
| Issuer URL | `https://id.example.com` |
| Client ID / secret | from step 3 |
| Scopes | `openid profile email groups` |
| Groups claim | `groups` |

## 8. Kanidm

Kanidm is set up with its command-line tool. Run these as an `idm_admin`:

```bash
kanidm system oauth2 create mbl "MBL" https://mbl.example.com
```

```bash
kanidm system oauth2 add-redirect-url mbl https://mbl.example.com/api/v1/auth/oidc/callback
```

```bash
kanidm group create mbl_users
```

```bash
kanidm group add-members mbl_users anna
```

```bash
kanidm system oauth2 update-scope-map mbl mbl_users openid profile email groups
```

```bash
kanidm system oauth2 prefer-short-username mbl
```

```bash
kanidm system oauth2 show-basic-secret mbl
```

The last command prints the client secret.

- **Usernames:** `prefer-short-username` makes `preferred_username` read `anna` instead of
  `anna@idm.example.com`.
- **Who may sign in:** only members of a group in the scope map may sign in at all, so
  Kanidm itself limits who can use MBL.
- **Group names:** Kanidm writes groups with their domain, e.g.
  `mbl_users@idm.example.com`. Write them that way in MBL's **Allowed groups** and
  **Administrator groups**.
- **Signing and PKCE:** Kanidm signs with ES256 and requires PKCE. MBL supports both.

The **issuer** is `https://idm.example.com/oauth2/openid/mbl` (the last part is the client
name).

In MBL:

| Field | Value |
|---|---|
| Issuer URL | `https://idm.example.com/oauth2/openid/mbl` |
| Client ID | `mbl` |
| Client secret | from `show-basic-secret` |
| Scopes | `openid profile email groups` |
| Groups claim | `groups` |

## 9. Google

Google is good for "my family all have Gmail". It has **no groups**, so control access in MBL:
leave **Make an MBL account…** off and send [invitations](#122-joining-from-an-invitation),
let each person link Google to their existing account, or turn on **same confirmed email**
for accounts whose email you have set.

**Why each server needs its own Google project:** Google only sends people back to addresses
registered in advance, and only to `https` on a real domain name. Every MBL server has its
own address, so MBL cannot ship one shared Google client.

1. Open the [Google Cloud console](https://console.cloud.google.com/) and create a project,
   e.g. "MBL".
2. **Google Auth Platform → Branding** (older consoles: **APIs & Services → OAuth consent
   screen**):
   - Enter an app name and a support email.
   - Under **Audience** choose **External**.
   - Leave it in **Testing** and add each person's Google address under **Test users**.
   - Only `openid`, `email` and `profile` are needed, which do not require Google's review.
3. **Clients → Create client** (older: **Credentials → Create credentials → OAuth client
   ID**):
   - Application type **Web application**.
   - **Authorized redirect URIs:** the redirect URI from MBL.
4. Copy the **Client ID** and **Client secret**.

Google accepts only `https` redirect URIs on a real domain name, plus `http://localhost` for
testing. A LAN address such as `http://192.168.1.20:8420` is refused. Use your DuckDNS, Funnel
or other public name.

In MBL:

| Field | Value |
|---|---|
| Issuer URL | `https://accounts.google.com` |
| Client ID / secret | from step 4 |
| Scopes | `openid profile email` |
| Username claim | `email` (Google has no `preferred_username`) |
| Groups claim, Allowed / Administrator groups | leave empty |

## 10. Microsoft Entra ID

For Microsoft work or school accounts (Entra ID, formerly Azure AD).

1. In the [Azure portal](https://portal.azure.com/) open **Microsoft Entra ID → App
   registrations → New registration**.
2. Fill in the registration:
   - **Name:** `MBL`.
   - **Supported account types:** **Accounts in this organizational directory only** (single
     tenant).
   - **Redirect URI:** platform **Web**, value: the redirect URI from MBL.
3. On the **Overview** page, copy the **Application (client) ID** and the **Directory
   (tenant) ID**.
4. **Certificates & secrets → New client secret.** Copy the **Value**, not the Secret ID.
   Secrets expire, after 6–24 months. Put a reminder in your calendar; when it expires,
   sign-in fails with a token error.
5. **Token configuration:**
   - **Add optional claim → ID → `email`**, so MBL gets an email address.
   - **Add groups claim → Security groups**, ID token: **Group ID**.
6. Optional: under **Enterprise applications → MBL → Properties**, set **Assignment
   required** to **Yes**, then assign users or groups. Others are refused by Microsoft.

**Groups:** Entra sends groups as **object IDs** (GUIDs such as
`5f1c…-…`), not names. Copy them from **Groups → *your group* → Object ID** into MBL's
**Allowed groups** or **Administrator groups**.

**Email:** Entra does not send `email_verified`, so **same confirmed email** does not link
anyone. Link accounts from the Account page instead.

The **issuer** is `https://login.microsoftonline.com/<tenant-id>/v2.0`, with the Directory
(tenant) ID from step 3. The `common` or `organizations` issuers do not work: their tokens name
the person's own tenant, which never matches.

In MBL:

| Field | Value |
|---|---|
| Issuer URL | `https://login.microsoftonline.com/<tenant-id>/v2.0` |
| Client ID / secret | from steps 3 and 4 |
| Scopes | `openid profile email` |
| Username claim | `preferred_username` (the sign-in name) |
| Groups claim | `groups` |

## 11. Other providers

Any provider that follows OpenID Connect Core and Discovery should work: Zitadel, Logto,
Casdoor, Okta, Auth0, GitLab, Gitea/Forgejo, Nextcloud's OIDC app and others. What MBL needs:

- **Discovery:** `<issuer>/.well-known/openid-configuration`.
- **Flow:** the Authorization Code flow (`response_type=code`).
- **Redirects:** the redirect URI registered exactly.
- **Signing:** ID tokens signed with RS*, PS*, ES256/384 or EdDSA (or HS256 with the client
  secret). Unsigned tokens (`alg: none`) are always refused.
- **Client authentication:** the secret as HTTP Basic (`client_secret_basic`). If discovery
  says the provider only supports `client_secret_post`, MBL sends it in the form instead.

GitHub is **not** an OpenID Connect provider (it is plain OAuth 2.0) and cannot be used
directly; put Authentik, Keycloak or Dex in front of it.

## 12. Accounts: linking, new accounts, administrators

### 12.1 Linking an existing account

Each person, signed in to MBL with their password, opens **Account & security → Sign-in &
security → Single sign-on** and presses **Link *provider***. They sign in at the provider and
come back with "Linked". From then on the button on the login page signs them in.

A provider account can belong to one MBL account only. An MBL account can have several
providers linked, e.g. Authentik at home and Google as a fallback. **Unlink** removes a link.

Managed profiles (children's profiles) cannot use SSO. They are entered from a parent account
with a PIN as before.

### 12.2 Joining from an invitation

On an invitation page (`/invite/<code>`) every provider has a **Join with *provider***
button next to the username and password form.

- The account gets the invitation's libraries and age limit. It is never made an
  administrator then; **Administrator groups** still apply from the next SSO sign-in.
- **Allowed groups** still apply. Someone outside them is sent back to the invitation
  with a message, and the invitation stays unused.
- If that provider account is already linked to an MBL account, it simply signs in, and
  the invitation stays unused.
- An invitation that has expired or was used cannot start a sign-in. If it is used up
  while the person is at the provider, they see "This invitation was used up".

For Google this is the safest setup: leave **Make an MBL account…** off and send invitations.

### 12.3 Accounts made at first sign-in

With **Make an MBL account…** on, MBL makes the account from the provider's claims:

- **Username:** from the username claim.
- **Display name:** from `name`.
- **Email:** stored, and marked confirmed only if the provider says it is verified.
- **Libraries:** the ones ticked under **Libraries for new accounts**.

The account gets a long random password nobody knows. If the person also wants to sign in with
a password, for example in an app without SSO, an administrator can use **Reset password** on
the Users page to give them a link or a temporary password.

### 12.4 Administrators from groups

When **Administrator groups** is not empty, MBL sets the administrator role at **every** SSO
sign-in:

- member of an administrator group → administrator;
- not a member → **not** an administrator, even if the account was an administrator before.

Two consequences:

- **Put your own account in an administrator group** before you turn this on, or your next SSO
  sign-in takes your administrator role away. The last administrator is never demoted: MBL
  logs a warning instead.
- A password sign-in does not change the role. The role only changes when someone signs in
  with SSO.

Leave **Administrator groups** empty if you prefer to manage administrators only on the Users
page.

### 12.5 Apps that do not use the browser

The MBL Android app, Jellyfin apps, DLNA, the MCP server and the CLI do not do SSO. Use:

- **Quick Connect** (**Sign in a device**) from a browser where you are signed in with SSO.
  It works for the Android app, TV mode and Jellyfin apps.
- **API tokens** for agents and scripts.

## 13. Security notes

- **Two-factor sign-in at the provider replaces MBL's.** An SSO sign-in does not ask for MBL's
  TOTP code or email code, and the rule that administrators on the internet need TOTP does not
  apply to it. Turn on two-factor or passkeys at the provider (Authelia `two_factor`,
  Authentik MFA stages, Keycloak OTP/WebAuthn, Pocket ID passkeys) for everyone who can sign in
  to MBL, above all for administrators.
- **Signing out of MBL does not sign you out at the provider.** The next **Sign in with …**
  may then go straight through without a password. Sign out at the provider on shared
  computers.
- **Changes at the provider:** a person removed at the provider, or from an allowed group,
  cannot sign in to MBL with SSO again. Sessions they already have stay valid until they
  expire or you revoke them (Users page). Their MBL password, if they know one, still works.
- **The client secret** is stored in MBL's database like other secrets and is never sent to
  browsers. Rotate it at the provider and paste the new one into MBL.
- **"Same confirmed email"** trusts the provider's `email_verified` claim. Turn it on only for
  providers whose users cannot set an unverified address of someone else (Google, and your own
  Authentik/Keycloak if self-registration is off or verifies email).
- MBL logs every SSO sign-in, refusal and role change under the log target `mbl::oidc`
  (**Administration → Diagnostic logs**). Tokens and codes are never logged.

## 14. Troubleshooting

### Errors shown in MBL

When a sign-in fails, the person is sent back to the login page (or to the Account page when
linking) with a message. The full reason is always in **Administration → Diagnostic logs**: filter on
`oidc`.

| Message (key in the address) | Usual cause | Fix |
|---|---|---|
| No MBL account is linked (`no_account`) | First sign-in, nothing linked, new accounts off. | Link it from the Account page, turn on **same confirmed email**, or turn on **Make an MBL account…**. |
| Not in a group that may use MBL (`not_allowed`) | **Allowed groups** set, but the claim is missing or named differently. | In the log, MBL lists the groups it received. Common reasons: `groups` scope missing (Authelia, Pocket ID, Kanidm), no group mapper (Keycloak), group IDs rather than names (Entra), names with a domain (Kanidm) or a leading `/` (Keycloak full path). |
| Cancelled at the provider (`denied`) | The person pressed Cancel or Deny, or the provider's access policy refused them. | Check the provider's own log and access policy. |
| Took too long or already used (`expired`) | More than 10 minutes at the provider, MBL restarted meanwhile, or the browser went back and resent the callback. | Try again. |
| Finished in another browser (`browser`) | The `mbl_oidc` cookie did not come back. | See [The cookie](#the-cookie-browser) below. |
| Invitation used up (`invite`) | The invitation was used, or expired, while the person was at the provider. | Make a new invitation. |
| Already linked to another MBL account (`taken`) | That provider account is linked to someone else. | Unlink it there first. |
| Provider turned off (`disabled`) | The provider was turned off or removed during the sign-in. | Turn it back on. |
| Answer could not be accepted (`token`, `provider`) | The token exchange or the ID token check failed. | Read the log line; see below. |

### At the provider, before coming back

- **"Invalid redirect URI" / "redirect_uri_mismatch" / "The request is missing a required
  parameter"**: the provider does not know the exact redirect URI MBL sent.
  - Compare the URI on MBL's admin card with the provider's, character by character: `http`
    vs `https`, port, trailing slash, host name.
  - In 9 of 10 cases `server.public_url` is not set, or MBL was opened through another
    address.
- **"Invalid client" / "unauthorized_client"**: wrong client ID, or a public client where a
  confidential one is expected (or the other way round). Some providers also refuse when
  PKCE is required but turned off in their settings.

### Log lines and what they mean

| Log text (target `mbl::oidc`) | Meaning and fix |
|---|---|
| `the provider calls itself "X", not "Y"; use its issuer exactly` | The issuer in MBL differs from what discovery reports. Copy the issuer from the provider (Authentik: with slash; Keycloak: with `/realms/<realm>`; Entra: tenant ID and `/v2.0`). |
| `could not connect to <host>` / `did not answer within 10 seconds` | The **MBL server** cannot reach the provider. Common causes: Docker DNS, split DNS (the public name resolves to the router from inside), a firewall, or NAT hairpinning. Test from the MBL machine, e.g. `curl https://auth.example.com/.well-known/openid-configuration`. If needed, add the name to the MBL host's `/etc/hosts` with the provider's LAN address. |
| `the request to <host> failed` with a certificate | The provider's certificate is not trusted by the MBL server: a self-signed or own-CA certificate. Install your CA in the MBL machine's system trust store (Debian/Raspberry Pi OS: copy it to `/usr/local/share/ca-certificates/` and run `sudo update-ca-certificates`; Windows: import it into **Trusted Root Certification Authorities** of the local computer), then restart MBL. |
| `<url> redirects (302); use the address it redirects to` | The issuer or an endpoint redirects, often `http` to `https`, or a missing slash. Enter the final address. |
| `<token endpoint> answered 400 invalid_grant` | The code was used twice, expired, or the redirect URI or PKCE verifier differed. Usually caused by a proxy that retries requests, or by two MBL instances behind one name. |
| `<token endpoint> answered 401 invalid_client` | Wrong client secret. For Authelia use the random password, not the digest. For Entra use the secret *Value*. The secret may also have expired. |
| `the token response has no id_token` | The `openid` scope is not allowed for this client at the provider. |
| `the ID token's issuer is "X", expected "Y"` | The provider's discovery document and its tokens name different issuers, e.g. one with and one without a slash, or a provider that builds its issuer from the request's host name and was reached under two names (MBL server vs. browser). Make the provider use one fixed external URL (Keycloak `KC_HOSTNAME`, Authentik's `AUTHENTIK_HOST`/brand domain, Authelia's session domain). |
| `… is in none of the allowed groups (has [...])` | Shows the groups MBL actually received. Compare them with **Allowed groups**. |
| `the ID token is for [...], not this client id` | Client ID typo, or a client with several audiences. |
| `the ID token has expired (check the server clocks)` / `issued in the future` | The clocks of MBL and the provider differ by more than two minutes. Turn on NTP on both, e.g. `timedatectl set-ntp true`. |
| `the ID token's nonce does not match this sign-in` | A proxy or a browser extension replayed an old answer. Try again. |
| `signed with a key the provider does not list` | The provider rotated its keys. MBL fetches them again once; if it persists, check the provider's JWKS. |
| `unsupported or disallowed signing algorithm` | The provider signs with something MBL does not accept (e.g. `none`, or HS256 without a client secret in MBL). Choose a signing key at the provider (Authentik), or set the client secret. |
| `userinfo could not be read; using the ID token only` | Not fatal. Email and groups may be missing. Check the client's scopes and that the access token is allowed to read userinfo. |
| `not in an admin group, but the last administrator stays one` | See [12.4](#124-administrators-from-groups). |

### The cookie (`browser`)

The sign-in is tied to the browser with the cookie `mbl_oidc` (path `/api/v1/auth/oidc`,
`SameSite=Lax`, 10 minutes). It goes missing when:

- **The host name changes during the sign-in.** For example, you start on
  `http://192.168.1.20:8420`, but the redirect URI points to `https://mbl.example.com`. The
  cookie belongs to the first name. Open MBL with the same address as `public_url`.
- **Cookies are blocked** for MBL's address, by strict privacy settings or an extension.
- **The provider opens in another app or browser**, for example an in-app browser on a phone,
  or a passkey prompt that opens the system browser. Copy the MBL address into the same
  browser and start there.

### MBL behind a reverse proxy

- **Set `server.public_url`** (see [2.1](#21-give-mbl-one-fixed-address)).
- **Pass the path through:** the proxy must forward `/api/v1/auth/oidc/callback` to MBL
  unchanged, including the query string.
- **Watch for caching and authentication layers:** the proxy must not cache that path. It also
  must not put its own forward-auth (for example Authelia or Authentik outposts) in front of
  `/api/v1/auth/oidc/*`: the callback has to reach MBL directly.

### Still stuck

1. Run **Test issuer** in MBL. If it fails, the problem is between the MBL server and the
   provider (connection, certificate, issuer).
2. Try in a private window with the browser's developer tools open (**Network** tab, "Preserve
   log"). Follow the redirects: `…/start`, then the provider, then `…/callback`, then `/sso`
   or `/login?sso_error=…`.
3. Read the `mbl::oidc` lines in **Administration → Diagnostic logs** at the same time.
