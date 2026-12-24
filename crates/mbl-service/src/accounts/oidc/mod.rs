//! Single sign-on through OpenID Connect (Authentik, Authelia, Keycloak, Pocket ID, Google,
//! Microsoft Entra …).
//!
//! The flow is the Authorization Code flow with PKCE (S256), a `state` bound to the browser by
//! a short cookie, and a `nonce` in the ID token. MBL is a confidential client when a client
//! secret is set and a public client otherwise. After the provider sends the browser back,
//! MBL exchanges the code, checks the ID token (signature from the provider's JWKS, issuer,
//! audience, expiry, nonce), reads more claims from the userinfo endpoint when there is one,
//! and finds the MBL account: a linked identity, a verified email (when allowed) or a new
//! account (when allowed). The browser then trades a one-time code for an MBL session, so no
//! session token ever appears in a URL.

pub mod jwt;

use mbl_db::repo::{access, invites};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use mbl_core::time::now_ms;
use mbl_core::{Actor, Error, LibraryId, Result, UserId};
use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::users::{NewUser, UsersRepo};
use mbl_db::repo::{email, oidc as repo};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::auth::{AuthService, DeviceInfo};
use crate::users::{AdminChange, follow_admin_groups};

const SETTINGS_KEY: &str = "oidc_providers";
const SECRET_SET: &str = "<set>";
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const PENDING_TTL_MS: i64 = 10 * 60_000;
const DONE_TTL_MS: i64 = 60_000;
const MAX_PENDING: usize = 1000;
const DISCOVERY_TTL_MS: i64 = 60 * 60_000;
const MAX_BODY: usize = 512 * 1024;
const MAX_PROVIDERS: usize = 8;
/// The path the provider sends the browser back to, the same for every provider.
pub const CALLBACK_PATH: &str = "/api/v1/auth/oidc/callback";
/// The cookie that ties a sign-in's `state` to the browser that started it.
pub const STATE_COOKIE: &str = "mbl_oidc";

/// One provider, as administrators set it up.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OidcProvider {
    /// Short id used in MBL (`authentik`, `google`); letters, digits and `-`.
    pub id: String,
    /// The button text: "Sign in with {name}".
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The issuer URL; MBL reads `<issuer>/.well-known/openid-configuration`.
    pub issuer: String,
    pub client_id: String,
    /// Never returned: `<set>` when one is stored. Send `<set>` back to keep it, empty to
    /// remove it (a public client).
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default = "default_scopes")]
    pub scopes: String,
    /// The claim new accounts take their username from.
    #[serde(default = "default_username_claim")]
    pub username_claim: String,
    /// The claim with the person's groups; dots reach into objects (`realm_access.roles`).
    #[serde(default = "default_groups_claim")]
    pub groups_claim: String,
    /// When not empty, only members of one of these groups may sign in.
    #[serde(default)]
    pub allowed_groups: Vec<String>,
    /// When not empty, members of these groups are administrators and others are not.
    #[serde(default)]
    pub admin_groups: Vec<String>,
    /// Make an MBL account the first time someone signs in.
    #[serde(default)]
    pub auto_create: bool,
    /// Sign in to the MBL account with the same confirmed email, when the provider says the
    /// address is verified.
    #[serde(default)]
    pub link_by_email: bool,
    /// Libraries new accounts may see; empty means all.
    #[serde(default)]
    pub library_ids: Vec<LibraryId>,
    /// Linked MBL accounts (read only).
    #[serde(default)]
    pub linked_accounts: i64,
}

fn yes() -> bool {
    true
}
fn default_scopes() -> String {
    "openid profile email".into()
}
fn default_username_claim() -> String {
    "preferred_username".into()
}
fn default_groups_claim() -> String {
    "groups".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OidcSettings {
    pub providers: Vec<OidcProvider>,
    /// The redirect URI to register at every provider.
    #[serde(default)]
    pub redirect_uri: String,
}

/// A sign-in button on the login page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OidcLoginOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartOidcRequest {
    /// Where to go afterwards: a path on this site.
    #[serde(default)]
    pub next: Option<String>,
    /// Link the provider account to the signed-in MBL account instead of signing in.
    #[serde(default)]
    pub link: bool,
    /// Make the account from this invitation (its libraries and age limit) when the provider
    /// account is not linked yet. The invitation is used up only when an account is made.
    #[serde(default)]
    pub invite: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartedOidc {
    /// Send the browser here.
    pub url: String,
    /// Set as the state cookie (the route does this).
    #[serde(skip)]
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RedeemOidcRequest {
    pub code: String,
}

/// What testing a provider found.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OidcTestResult {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: Option<String>,
    pub signing_algorithms: Vec<String>,
    pub keys: usize,
    pub pkce: bool,
    /// Things worth fixing, in words for the administrator.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkedIdentity {
    pub id: i64,
    pub provider: String,
    pub provider_name: String,
    pub email: Option<String>,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
}

/// How a finished callback ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallbackOutcome {
    /// Signed in: the browser redeems `code` and goes to `next`.
    SignedIn { code: String, next: String },
    /// The provider account was linked to the signed-in MBL account.
    Linked,
    /// Refused; `reason` is a short key the web app explains, `link` whether it was a link,
    /// `invite` the invitation it was started from (the browser goes back to it).
    Failed { reason: &'static str, link: bool, invite: Option<String> },
}

#[derive(Debug, Clone, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    userinfo_endpoint: Option<String>,
    jwks_uri: String,
    #[serde(default)]
    code_challenge_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    #[serde(default)]
    id_token_signing_alg_values_supported: Option<Vec<String>>,
}

struct Pending {
    provider: String,
    verifier: String,
    nonce: String,
    redirect_uri: String,
    next: String,
    link_user: Option<UserId>,
    invite: Option<String>,
    created: i64,
}

#[derive(Default)]
struct Caches {
    discovery: HashMap<String, (Discovery, i64)>,
    jwks: HashMap<String, (jwt::Jwks, i64)>,
    pending: HashMap<String, Pending>,
    done: HashMap<String, (UserId, i64)>,
}

#[derive(Clone)]
pub struct OidcService {
    db: Db,
    auth: AuthService,
    http: reqwest::Client,
    caches: Arc<Mutex<Caches>>,
}

impl std::fmt::Debug for OidcService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OidcService")
    }
}

fn random(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| Error::Internal(format!("random: {e}").into()))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

pub(crate) fn local_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".home.arpa")
    {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

/// The issuer must be https, except on the home network (a provider on the LAN over http).
fn check_url(raw: &str, what: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(raw.trim())
        .map_err(|_| Error::Validation(format!("{what} is not a valid address")))?;
    let host = url.host_str().unwrap_or_default();
    let ok = match url.scheme() {
        "https" => true,
        "http" => local_host(host),
        _ => false,
    };
    if !ok || !url.username().is_empty() || url.password().is_some() || url.query().is_some() {
        return Err(Error::Validation(format!(
            "{what} must be an https address (http only for a provider on the home network)"
        )));
    }
    Ok(url)
}

pub(crate) fn clean_list(values: &[String]) -> Vec<String> {
    let mut out: Vec<String> = values
        .iter()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty() && v.len() <= 200)
        .collect();
    out.dedup();
    out.truncate(64);
    out
}

fn claim_name(raw: &str, what: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.len() > 100
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-:/".contains(c))
    {
        return Err(Error::Validation(format!(
            "{what} must be a claim name like preferred_username"
        )));
    }
    Ok(name.into())
}

fn validated(mut p: OidcProvider, stored: Option<&OidcProvider>) -> Result<OidcProvider> {
    p.id = p.id.trim().to_ascii_lowercase();
    if p.id.is_empty()
        || p.id.len() > 32
        || !p.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(Error::Validation("provider id must be 1-32 letters, digits or '-'".into()));
    }
    p.name = p.name.trim().into();
    if p.name.is_empty() || p.name.chars().count() > 40 || p.name.chars().any(char::is_control) {
        return Err(Error::Validation("provider name must be 1-40 characters".into()));
    }
    p.issuer = check_url(&p.issuer, "the issuer")?.as_str().trim_end_matches('/').to_owned();
    // Keep the slash some providers put at the end of their issuer (Authentik): it must match
    // the `iss` claim exactly, so use what discovery says when signing in.
    p.client_id = p.client_id.trim().into();
    if p.client_id.is_empty() || p.client_id.len() > 500 {
        return Err(Error::Validation("client id is required".into()));
    }
    p.client_secret = match p.client_secret.as_deref().map(str::trim) {
        Some(SECRET_SET) => stored.and_then(|s| s.client_secret.clone()),
        Some("") | None => None,
        Some(secret) if secret.len() <= 1000 => Some(secret.into()),
        Some(_) => return Err(Error::Validation("client secret is too long".into())),
    };
    let scopes: Vec<&str> = p.scopes.split_whitespace().collect();
    if !scopes.contains(&"openid") || scopes.len() > 20 || scopes.iter().any(|s| s.len() > 100) {
        return Err(Error::Validation("scopes must include openid".into()));
    }
    p.scopes = scopes.join(" ");
    p.username_claim = claim_name(&p.username_claim, "username claim")?;
    p.groups_claim = claim_name(&p.groups_claim, "groups claim")?;
    p.allowed_groups = clean_list(&p.allowed_groups);
    p.admin_groups = clean_list(&p.admin_groups);
    p.library_ids.dedup();
    p.linked_accounts = 0;
    Ok(p)
}

/// A claim, following dots into objects (`realm_access.roles`).
fn claim<'a>(claims: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    if let Some(v) = claims.get(path) {
        return Some(v);
    }
    let mut parts = path.split('.');
    let mut value = claims.get(parts.next()?)?;
    for part in parts {
        value = value.get(part)?;
    }
    Some(value)
}

fn groups(claims: &Map<String, Value>, path: &str) -> Vec<String> {
    match claim(claims, path) {
        Some(Value::Array(items)) => {
            items.iter().filter_map(Value::as_str).map(str::to_owned).collect()
        }
        Some(Value::String(one)) => {
            one.split([',', ' ']).filter(|s| !s.is_empty()).map(str::to_owned).collect()
        }
        _ => vec![],
    }
}

fn in_any(groups: &[String], wanted: &[String]) -> bool {
    groups.iter().any(|g| wanted.iter().any(|w| w.eq_ignore_ascii_case(g) || w == g))
}

fn string<'a>(claims: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    claim(claims, name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn email_verified(claims: &Map<String, Value>) -> bool {
    match claims.get("email_verified") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// A username MBL accepts, from what the provider says.
pub(crate) fn username_from(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@') { c } else { '-' })
        .take(56)
        .collect();
    let cleaned = cleaned.trim_matches('-').to_owned();
    if cleaned.is_empty() { "user".into() } else { cleaned }
}

fn safe_next(next: Option<&str>) -> String {
    match next.map(str::trim) {
        Some(p)
            if p.starts_with('/')
                && !p.starts_with("//")
                && !p.contains('\\')
                && p.len() <= 500 =>
        {
            p.into()
        }
        _ => "/".into(),
    }
}

impl OidcService {
    pub fn new(db: Db, auth: AuthService) -> Self {
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION"), " oidc"))
            .no_proxy()
            .build()
            .unwrap_or_default();
        Self { db, auth, http, caches: Arc::default() }
    }

    async fn stored(&self) -> Result<Vec<OidcProvider>> {
        let raw = SettingsRepo::new(self.db.clone()).get(SETTINGS_KEY).await?;
        Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
    }

    async fn provider(&self, id: &str) -> Result<OidcProvider> {
        self.stored().await?.into_iter().find(|p| p.id == id && p.enabled).ok_or(Error::NotFound)
    }

    /// The providers on the login page.
    pub async fn login_options(&self) -> Result<Vec<OidcLoginOption>> {
        Ok(self
            .stored()
            .await?
            .into_iter()
            .filter(|p| p.enabled)
            .map(|p| OidcLoginOption { id: p.id, name: p.name })
            .collect())
    }

    pub async fn settings(&self, actor: &Actor, base: &str) -> Result<OidcSettings> {
        actor.require_admin()?;
        let counts: HashMap<String, i64> = repo::counts(&self.db).await?.into_iter().collect();
        let providers = self
            .stored()
            .await?
            .into_iter()
            .map(|mut p| {
                p.client_secret = p.client_secret.map(|_| SECRET_SET.into());
                p.linked_accounts = counts.get(&p.id).copied().unwrap_or(0);
                p
            })
            .collect();
        Ok(OidcSettings { providers, redirect_uri: format!("{base}{CALLBACK_PATH}") })
    }

    pub async fn save(
        &self,
        actor: &Actor,
        settings: OidcSettings,
        base: &str,
    ) -> Result<OidcSettings> {
        actor.require_admin()?;
        if settings.providers.len() > MAX_PROVIDERS {
            return Err(Error::Validation(format!("at most {MAX_PROVIDERS} providers")));
        }
        let stored = self.stored().await?;
        let mut providers = Vec::new();
        for p in settings.providers {
            let old = stored.iter().find(|s| s.id == p.id.trim().to_ascii_lowercase());
            let p = validated(p, old)?;
            if providers.iter().any(|o: &OidcProvider| o.id == p.id) {
                return Err(Error::Validation(format!("two providers have the id {}", p.id)));
            }
            providers.push(p);
        }
        let json =
            serde_json::to_string(&providers).map_err(|e| Error::Internal(e.to_string().into()))?;
        SettingsRepo::new(self.db.clone()).set(SETTINGS_KEY, &json).await?;
        for gone in stored.iter().filter(|s| !providers.iter().any(|p| p.id == s.id)) {
            let n = repo::forget_provider(&self.db, &gone.id).await?;
            tracing::info!(target: "mbl::oidc", provider = %gone.id, unlinked = n, "SSO provider removed");
        }
        self.caches.lock().unwrap_or_else(|e| e.into_inner()).discovery.clear();
        self.settings(actor, base).await
    }

    async fn get_json(&self, url: &str, bearer: Option<&str>) -> Result<Value> {
        let mut request = self.http.get(url).header("accept", "application/json");
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|e| Error::External(short(&e, url)))?;
        read_json(response, url).await
    }

    async fn discovery(&self, issuer: &str) -> Result<Discovery> {
        let now = now_ms();
        if let Some((d, at)) =
            self.caches.lock().unwrap_or_else(|e| e.into_inner()).discovery.get(issuer)
            && now - at < DISCOVERY_TTL_MS
        {
            return Ok(d.clone());
        }
        let url = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
        let value = self.get_json(&url, None).await?;
        let d: Discovery = serde_json::from_value(value).map_err(|e| {
            Error::External(format!("{url} is not an OpenID Connect discovery document ({e})"))
        })?;
        if d.issuer.trim_end_matches('/') != issuer.trim_end_matches('/') {
            return Err(Error::External(format!(
                "the provider calls itself {:?}, not {issuer:?}; use its issuer exactly",
                d.issuer
            )));
        }
        for (endpoint, what) in [
            (&d.authorization_endpoint, "authorization endpoint"),
            (&d.token_endpoint, "token endpoint"),
            (&d.jwks_uri, "jwks_uri"),
        ] {
            check_url(endpoint, what)?;
        }
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .discovery
            .insert(issuer.into(), (d.clone(), now));
        Ok(d)
    }

    async fn jwks(&self, uri: &str, refresh: bool) -> Result<jwt::Jwks> {
        let now = now_ms();
        if let Some((keys, at)) =
            self.caches.lock().unwrap_or_else(|e| e.into_inner()).jwks.get(uri)
        {
            // Refetch for an unknown key at most once a minute.
            if now - at < if refresh { 60_000 } else { DISCOVERY_TTL_MS } {
                return Ok(keys.clone());
            }
        }
        let keys: jwt::Jwks = serde_json::from_value(self.get_json(uri, None).await?)
            .map_err(|e| Error::External(format!("the provider's keys could not be read ({e})")))?;
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .jwks
            .insert(uri.into(), (keys.clone(), now));
        Ok(keys)
    }

    /// Reads the provider's discovery document and keys (the admin's Test button).
    pub async fn test(&self, actor: &Actor, issuer: &str) -> Result<OidcTestResult> {
        actor.require_admin()?;
        let issuer = check_url(issuer, "the issuer")?.as_str().trim_end_matches('/').to_owned();
        self.caches.lock().unwrap_or_else(|e| e.into_inner()).discovery.remove(&issuer);
        let d = self.discovery(&issuer).await?;
        let keys = self.jwks(&d.jwks_uri, false).await?;
        let pkce = d
            .code_challenge_methods_supported
            .as_ref()
            .is_some_and(|m| m.iter().any(|m| m == "S256"));
        let mut warnings = Vec::new();
        if !pkce {
            warnings.push("The provider does not list PKCE (S256). MBL sends it anyway; most providers accept it.".into());
        }
        if keys.keys.is_empty() {
            warnings.push("The provider lists no signing keys. Sign-in only works with HS256 and a client secret.".into());
        }
        if d.userinfo_endpoint.is_none() {
            warnings.push("No userinfo endpoint: email and groups must be in the ID token.".into());
        }
        Ok(OidcTestResult {
            issuer: d.issuer,
            authorization_endpoint: d.authorization_endpoint,
            token_endpoint: d.token_endpoint,
            userinfo_endpoint: d.userinfo_endpoint,
            signing_algorithms: d.id_token_signing_alg_values_supported.unwrap_or_default(),
            keys: keys.keys.len(),
            pkce,
            warnings,
        })
    }

    /// Starts a sign-in (or, with `link`, linking to `actor`): returns the provider's
    /// authorization URL and the state for the cookie.
    pub async fn start(
        &self,
        provider_id: &str,
        req: StartOidcRequest,
        actor: Option<&Actor>,
        base: &str,
    ) -> Result<StartedOidc> {
        let provider = self.provider(provider_id).await?;
        let link_user = if req.link {
            let actor = actor.ok_or(Error::Unauthorized)?;
            if actor.is_managed {
                return Err(Error::Forbidden);
            }
            Some(actor.user_id)
        } else {
            None
        };
        let invite = match req.invite.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            Some(_) if link_user.is_some() => {
                return Err(Error::Validation("an invitation cannot be used to link".into()));
            }
            Some(code) => {
                let usable = invites::get_invite_by_code(&self.db, code)
                    .await?
                    .is_some_and(|i| i.used_at.is_none() && i.expires_at > now_ms());
                if !usable {
                    return Err(Error::Validation(
                        "the invitation has expired or was already used".into(),
                    ));
                }
                Some(code.to_owned())
            }
            None => None,
        };
        let d = self.discovery(&provider.issuer).await?;
        let (state, nonce, verifier) = (random(24)?, random(24)?, random(48)?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let redirect_uri = format!("{base}{CALLBACK_PATH}");
        let mut url = reqwest::Url::parse(&d.authorization_endpoint).map_err(|_| {
            Error::External("the provider's authorization endpoint is not valid".into())
        })?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &provider.client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("scope", &provider.scopes)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        let now = now_ms();
        let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        caches.pending.retain(|_, p| now - p.created < PENDING_TTL_MS);
        // Many unfinished sign-ins (someone pressing the button in a loop) push out the oldest
        // rather than locking everyone out.
        while caches.pending.len() >= MAX_PENDING {
            let oldest =
                caches.pending.iter().min_by_key(|(_, p)| p.created).map(|(k, _)| k.clone());
            match oldest {
                Some(key) => caches.pending.remove(&key),
                None => break,
            };
        }
        caches.pending.insert(
            state.clone(),
            Pending {
                provider: provider.id,
                verifier,
                nonce,
                redirect_uri,
                next: safe_next(req.next.as_deref()),
                link_user,
                invite,
                created: now,
            },
        );
        Ok(StartedOidc { url: url.into(), state })
    }

    /// The provider sent the browser back. `cookie_state` is the state cookie the browser
    /// carried; it must match `state`, so a sign-in started in one browser cannot be finished
    /// in another.
    pub async fn callback(
        &self,
        state: Option<&str>,
        code: Option<&str>,
        error: Option<&str>,
        error_description: Option<&str>,
        cookie_state: Option<&str>,
    ) -> CallbackOutcome {
        let pending = state
            .and_then(|s| self.caches.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(s));
        let Some(pending) = pending.filter(|p| now_ms() - p.created < PENDING_TTL_MS) else {
            tracing::warn!(target: "mbl::oidc", "SSO callback with an unknown or expired state");
            return CallbackOutcome::Failed { reason: "expired", link: false, invite: None };
        };
        let link = pending.link_user.is_some();
        let invite = pending.invite.clone();
        if cookie_state != state {
            tracing::warn!(target: "mbl::oidc", provider = %pending.provider, "SSO callback from another browser than the one that started it (state cookie missing or different)");
            return CallbackOutcome::Failed { reason: "browser", link, invite };
        }
        if let Some(error) = error {
            tracing::warn!(target: "mbl::oidc", provider = %pending.provider, error, description = error_description.unwrap_or_default(), "the SSO provider refused the sign-in");
            let reason = if error == "access_denied" { "denied" } else { "provider" };
            return CallbackOutcome::Failed { reason, link, invite };
        }
        let Some(code) = code else {
            return CallbackOutcome::Failed { reason: "provider", link, invite };
        };
        match self.finish(&pending, code).await {
            Ok(Finished::SignedIn(user)) => {
                let Ok(one_time) = random(24) else {
                    return CallbackOutcome::Failed { reason: "server", link, invite };
                };
                let now = now_ms();
                let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
                caches.done.retain(|_, (_, at)| now - *at < DONE_TTL_MS);
                caches.done.insert(one_time.clone(), (user, now));
                CallbackOutcome::SignedIn { code: one_time, next: pending.next }
            }
            Ok(Finished::Linked) => CallbackOutcome::Linked,
            Err(Refused(reason, detail)) => {
                tracing::warn!(target: "mbl::oidc", provider = %pending.provider, reason, detail = %detail, "SSO sign-in refused");
                CallbackOutcome::Failed { reason, link, invite }
            }
        }
    }

    /// The browser trades the callback's one-time code for an MBL session.
    pub async fn redeem(&self, code: &str, device: &DeviceInfo) -> Result<String> {
        let now = now_ms();
        let user = {
            let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
            caches.done.remove(code).filter(|(_, at)| now - at < DONE_TTL_MS).map(|(u, _)| u)
        };
        let user = user.ok_or(Error::Unauthorized)?;
        self.auth.create_session_for_user(user, device).await
    }

    async fn finish(
        &self,
        pending: &Pending,
        code: &str,
    ) -> std::result::Result<Finished, Refused> {
        let token = |e: Error| Refused("token", e.to_string());
        let provider = self
            .provider(&pending.provider)
            .await
            .map_err(|_| Refused("disabled", "provider removed or turned off".into()))?;
        let d = self.discovery(&provider.issuer).await.map_err(token)?;

        // Exchange the code.
        let mut form = vec![
            ("grant_type", "authorization_code".to_owned()),
            ("code", code.to_owned()),
            ("redirect_uri", pending.redirect_uri.clone()),
            ("code_verifier", pending.verifier.clone()),
            ("client_id", provider.client_id.clone()),
        ];
        let mut request = self.http.post(&d.token_endpoint).header("accept", "application/json");
        if let Some(secret) = provider.client_secret.as_deref() {
            let basic = d
                .token_endpoint_auth_methods_supported
                .as_ref()
                .is_none_or(|m| m.iter().any(|m| m == "client_secret_basic"));
            if basic {
                let enc = |s: &str| url_form(s);
                let pair = format!("{}:{}", enc(&provider.client_id), enc(secret));
                request =
                    request.header("authorization", format!("Basic {}", STANDARD.encode(pair)));
            } else {
                form.push(("client_secret", secret.to_owned()));
            }
        }
        let body =
            form.iter().map(|(k, v)| format!("{k}={}", url_form(v))).collect::<Vec<_>>().join("&");
        let response = request
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| Refused("token", short(&e, &d.token_endpoint)))?;
        let tokens = read_json(response, &d.token_endpoint).await.map_err(token)?;
        let id_token = tokens["id_token"].as_str().ok_or_else(|| {
            Refused(
                "token",
                "the token response has no id_token (is the openid scope allowed?)".into(),
            )
        })?;

        // Check the ID token.
        let expect = jwt::Expect {
            issuer: &d.issuer,
            client_id: &provider.client_id,
            nonce: &pending.nonce,
            client_secret: provider.client_secret.as_deref(),
            now_secs: now_ms() / 1000,
        };
        let keys = self.jwks(&d.jwks_uri, false).await.map_err(token)?;
        let mut claims = match jwt::verify(id_token, &keys, &expect) {
            Err(jwt::TokenError::UnknownKey) => {
                let keys = self.jwks(&d.jwks_uri, true).await.map_err(token)?;
                jwt::verify(id_token, &keys, &expect)
            }
            other => other,
        }
        .map_err(|e| Refused("token", e.to_string()))?;

        // Many providers put email and groups only in userinfo.
        if let (Some(endpoint), Some(access)) =
            (d.userinfo_endpoint.as_deref(), tokens["access_token"].as_str())
        {
            match self.get_json(endpoint, Some(access)).await {
                Ok(Value::Object(info)) if info.get("sub") == claims.get("sub") => {
                    for (k, v) in info {
                        claims.entry(k).or_insert(v);
                    }
                }
                Ok(_) => {
                    tracing::warn!(target: "mbl::oidc", provider = %provider.id, "userinfo answered for another subject; ignored")
                }
                Err(e) => {
                    tracing::warn!(target: "mbl::oidc", provider = %provider.id, error = %e, "userinfo could not be read; using the ID token only")
                }
            }
        }
        self.account(&provider, &d.issuer, &claims, pending.link_user, pending.invite.as_deref())
            .await
    }

    async fn account(
        &self,
        provider: &OidcProvider,
        issuer: &str,
        claims: &Map<String, Value>,
        link_user: Option<UserId>,
        invite: Option<&str>,
    ) -> std::result::Result<Finished, Refused> {
        let db = |e: Error| Refused("server", e.to_string());
        let subject = string(claims, "sub").unwrap_or_default().to_owned();
        let email_claim = string(claims, "email").map(str::to_owned);
        let member_of = groups(claims, &provider.groups_claim);
        if !provider.allowed_groups.is_empty() && !in_any(&member_of, &provider.allowed_groups) {
            return Err(Refused(
                "not_allowed",
                format!("{subject} is in none of the allowed groups (has {member_of:?})"),
            ));
        }
        let now = now_ms();
        if let Some(user) = link_user {
            repo::link(&self.db, user, &provider.id, issuer, &subject, email_claim.as_deref(), now)
                .await
                .map_err(|e| match e {
                    Error::Conflict(m) => Refused("taken", m),
                    other => db(other),
                })?;
            tracing::info!(target: "mbl::oidc", provider = %provider.id, user_id = %user, "SSO account linked");
            return Ok(Finished::Linked);
        }
        let users = UsersRepo::new(self.db.clone());
        let user = if let Some(user) =
            repo::sign_in(&self.db, &provider.id, &subject, email_claim.as_deref(), now)
                .await
                .map_err(db)?
        {
            user
        } else if let Some(user) =
            match (&email_claim, provider.link_by_email && email_verified(claims)) {
                (Some(address), true) => {
                    email::user_by_verified_email(&self.db, address).await.map_err(db)?
                }
                _ => None,
            }
        {
            let managed = access::get_user_security_info(&self.db, user)
                .await
                .map_err(db)?
                .is_some_and(|i| i.is_managed);
            if managed {
                return Err(Refused(
                    "no_account",
                    "the account with this email is a managed profile".into(),
                ));
            }
            repo::link(&self.db, user, &provider.id, issuer, &subject, email_claim.as_deref(), now)
                .await
                .map_err(db)?;
            tracing::info!(target: "mbl::oidc", provider = %provider.id, user_id = %user, "SSO account linked by verified email");
            user
        } else if invite.is_some() || provider.auto_create {
            self.create(provider, issuer, claims, email_claim.as_deref(), invite).await?
        } else {
            return Err(Refused(
                "no_account",
                format!("no MBL account is linked to {subject} at {}", provider.id),
            ));
        };

        // Administrators follow the admin groups, when there are any.
        if !provider.admin_groups.is_empty() {
            let want = in_any(&member_of, &provider.admin_groups);
            let change = follow_admin_groups(&users, user, want).await.map_err(|e| match e {
                Error::NotFound => Refused("no_account", "account deleted".into()),
                other => db(other),
            })?;
            match change {
                AdminChange::None => {}
                AdminChange::Changed => {
                    tracing::info!(target: "mbl::oidc", user_id = %user, admin = want, "administrator role set from SSO groups");
                }
                AdminChange::LastAdminKept => {
                    tracing::warn!(target: "mbl::oidc", user_id = %user, "not in an admin group, but the last administrator stays one");
                }
            }
        }
        tracing::info!(target: "mbl::oidc", provider = %provider.id, user_id = %user, "SSO sign-in");
        Ok(Finished::SignedIn(user))
    }

    async fn create(
        &self,
        provider: &OidcProvider,
        issuer: &str,
        claims: &Map<String, Value>,
        email_claim: Option<&str>,
        invite: Option<&str>,
    ) -> std::result::Result<UserId, Refused> {
        let db = |e: Error| Refused("server", e.to_string());
        let subject = string(claims, "sub").unwrap_or_default();
        let member_of = groups(claims, &provider.groups_claim);
        let wanted = string(claims, &provider.username_claim)
            .or_else(|| email_claim.and_then(|e| e.split('@').next()))
            .or_else(|| string(claims, "name"))
            .unwrap_or(subject);
        let base = username_from(wanted);
        let mut username = base.clone();
        let mut n = 2;
        while repo::username_taken(&self.db, &username).await.map_err(db)? {
            username = format!("{base}-{n}");
            n += 1;
            if n > 50 {
                return Err(Refused("server", "no free username".into()));
            }
        }
        let display: String = string(claims, "name")
            .or_else(|| string(claims, "preferred_username"))
            .unwrap_or(&username)
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        let password = mbl_auth::new_token().map_err(db)?.value;
        let hash = crate::blocking(move || mbl_auth::hash_password(&password)).await.map_err(db)?;
        // An invited account gets the invitation's libraries and age limit and is never made
        // an administrator here (administrator groups still apply at the next sign-in).
        let is_admin = invite.is_none()
            && !provider.admin_groups.is_empty()
            && in_any(&member_of, &provider.admin_groups);
        let new_user =
            NewUser { username: &username, display_name: &display, password_hash: &hash, is_admin };
        let user = if let Some(code) = invite {
            invites::register_with_invite(&self.db, code, &new_user, now_ms()).await.map_err(
                |e| match e {
                    Error::NotFound => {
                        Refused("invite", "the invitation was used up meanwhile".into())
                    }
                    other => db(other),
                },
            )?
        } else {
            let user =
                UsersRepo::new(self.db.clone()).insert(&new_user, now_ms()).await.map_err(db)?;
            if !provider.library_ids.is_empty() && !is_admin {
                access::set_user_libraries(&self.db, user, &provider.library_ids)
                    .await
                    .map_err(db)?;
            }
            user
        };
        if let Some(address) = email_claim.filter(|a| a.contains('@') && a.len() <= 254) {
            // A taken address is skipped: the account still works without it.
            if let Err(e) = email::set(&self.db, user, Some(address), email_verified(claims)).await
            {
                tracing::info!(target: "mbl::oidc", user_id = %user, error = %e, "email from SSO not stored");
            }
        }
        repo::link(&self.db, user, &provider.id, issuer, subject, email_claim, now_ms())
            .await
            .map_err(db)?;
        tracing::info!(target: "mbl::oidc", provider = %provider.id, user_id = %user, username = %username, admin = is_admin, invited = invite.is_some(), "account made at first SSO sign-in");
        Ok(user)
    }

    /// The provider accounts linked to the caller's MBL account.
    pub async fn linked(&self, actor: &Actor) -> Result<Vec<LinkedIdentity>> {
        let names: HashMap<String, String> =
            self.stored().await?.into_iter().map(|p| (p.id, p.name)).collect();
        Ok(repo::for_user(&self.db, actor.user_id)
            .await?
            .into_iter()
            .map(|i| LinkedIdentity {
                provider_name: names
                    .get(&i.provider)
                    .cloned()
                    .unwrap_or_else(|| i.provider.clone()),
                id: i.id,
                provider: i.provider,
                email: i.email,
                created_at: i.created_at,
                last_login_at: i.last_login_at,
            })
            .collect())
    }

    pub async fn unlink(&self, actor: &Actor, id: i64) -> Result<()> {
        if repo::unlink(&self.db, actor.user_id, id).await? { Ok(()) } else { Err(Error::NotFound) }
    }
}

enum Finished {
    SignedIn(UserId),
    Linked,
}

struct Refused(&'static str, String);

fn url_form(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn short(error: &reqwest::Error, url: &str) -> String {
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    if error.is_timeout() {
        format!("{host} did not answer within 10 seconds")
    } else if error.is_connect() {
        format!("could not connect to {host} (address, port, firewall or certificate)")
    } else {
        format!("the request to {host} failed")
    }
}

async fn read_json(response: reqwest::Response, url: &str) -> Result<Value> {
    let status = response.status();
    if response.content_length().is_some_and(|n| n as usize > MAX_BODY) {
        return Err(Error::External(format!("{url} answered with too much data")));
    }
    let bytes = response.bytes().await.map_err(|e| Error::External(short(&e, url)))?;
    if bytes.len() > MAX_BODY {
        return Err(Error::External(format!("{url} answered with too much data")));
    }
    let value: Option<Value> = serde_json::from_slice(&bytes).ok();
    if status.is_redirection() {
        return Err(Error::External(format!(
            "{url} redirects ({status}); use the address it redirects to"
        )));
    }
    if !status.is_success() {
        let detail = value
            .as_ref()
            .and_then(|v| v["error_description"].as_str().or_else(|| v["error"].as_str()))
            .map(|s| s.chars().take(200).collect::<String>())
            .unwrap_or_default();
        return Err(Error::External(format!("{url} answered {status} {detail}").trim().to_owned()));
    }
    value.ok_or_else(|| Error::External(format!("{url} did not answer with JSON")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn provider() -> OidcProvider {
        serde_json::from_value(json!({
            "id": " Authentik ", "name": "Authentik", "issuer": "https://auth.example.com/application/o/mbl/",
            "clientId": "abc", "clientSecret": "s3cret", "allowedGroups": [" mbl ", "", "mbl"],
        }))
        .unwrap()
    }

    #[test]
    fn providers_are_cleaned_and_secrets_kept() {
        let p = validated(provider(), None).unwrap();
        assert_eq!(p.id, "authentik");
        assert_eq!(p.issuer, "https://auth.example.com/application/o/mbl");
        assert_eq!(p.scopes, "openid profile email");
        assert_eq!(p.allowed_groups, vec!["mbl"]);
        let again = OidcProvider { client_secret: Some(SECRET_SET.into()), ..provider() };
        assert_eq!(validated(again, Some(&p)).unwrap().client_secret.as_deref(), Some("s3cret"));
        let removed = OidcProvider { client_secret: Some(String::new()), ..provider() };
        assert_eq!(validated(removed, Some(&p)).unwrap().client_secret, None);
    }

    #[test]
    fn issuers_must_be_https_except_on_the_home_network() {
        for (issuer, ok) in [
            ("http://auth.example.com", false),
            ("http://192.168.1.10:9000/application/o/mbl/", true),
            ("http://authelia.lan", true),
            ("http://100.101.1.2", true),
            ("ftp://auth.example.com", false),
            ("https://user:pw@auth.example.com", false),
        ] {
            let p = OidcProvider { issuer: issuer.into(), ..provider() };
            assert_eq!(validated(p, None).is_ok(), ok, "{issuer}");
        }
        let p = OidcProvider { scopes: "profile email".into(), ..provider() };
        assert!(validated(p, None).is_err());
    }

    #[test]
    fn groups_usernames_and_next_paths() {
        let claims: Map<String, Value> = serde_json::from_value(json!({
            "groups": ["MBL-Users", "admins"], "realm_access": { "roles": ["mbl"] }, "roles": "a b",
            "email_verified": "true",
        }))
        .unwrap();
        assert_eq!(groups(&claims, "groups"), vec!["MBL-Users", "admins"]);
        assert_eq!(groups(&claims, "realm_access.roles"), vec!["mbl"]);
        assert_eq!(groups(&claims, "roles"), vec!["a", "b"]);
        assert!(in_any(&groups(&claims, "groups"), &["mbl-users".into()]));
        assert!(email_verified(&claims));
        assert_eq!(username_from("Anna Svensson"), "Anna-Svensson");
        assert_eq!(username_from("  "), "user");
        assert_eq!(safe_next(Some("/item/3")), "/item/3");
        assert_eq!(safe_next(Some("//evil.example")), "/");
        assert_eq!(safe_next(Some("https://evil.example")), "/");
        assert_eq!(url_form("a b&c=d"), "a%20b%26c%3Dd");
    }
}
