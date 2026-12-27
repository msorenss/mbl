use mbl_db::repo::{access, invites};
use std::sync::Arc;

use mbl_auth::tokens::{ScopeSet, new_api_token, validate_allowed_networks};
use mbl_auth::totp::TotpSetup;
use mbl_auth::{STREAM_TOKEN_TTL_MS, StreamTokenClaims};
use mbl_core::{
    Actor, Error, LibraryAccess, LibraryId, PartId, Result, SessionId, UserId, time::now_ms,
};
use mbl_db::Db;
use mbl_db::repo::invites::InviteRow;
use mbl_db::repo::mcp::{self, ApiTokenInfo, NewApiToken};
use mbl_db::repo::remote_policy::get_remote_setting;
use mbl_db::repo::sessions::{NewSession, SessionInfo, SessionsRepo};
use mbl_db::repo::users::{NewUser, User, UsersRepo};
use mbl_remote::TailscaleAuthIdentity;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::ldap::LdapService;
use crate::{blocking, validate};

const SESSION_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Sliding expiry is refreshed at most this often to avoid a DB write per request.
const TOUCH_INTERVAL_MS: i64 = 60 * 60 * 1000;

#[derive(Debug, Clone, Default)]
pub struct DeviceInfo {
    pub device_name: Option<String>,
    pub client_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LoginResult {
    /// Shown to the client once; only its hash is stored.
    pub token: String,
    pub session_id: SessionId,
    pub user: User,
    /// An administrator set a temporary password; the client asks for a new one.
    pub must_change_password: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authenticated {
    pub actor: Actor,
    pub session_id: SessionId,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub totp_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateInviteRequest {
    #[serde(default)]
    pub library_ids: Vec<LibraryId>,
    #[serde(default)]
    pub content_rating_ceiling: Option<String>,
    /// Lifetime in hours (default 72 hours).
    #[serde(default = "default_invite_ttl")]
    pub ttl_hours: u32,
}

fn default_invite_ttl() -> u32 {
    72
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RegisterInviteRequest {
    pub code: String,
    pub username: String,
    pub password: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateApiTokenRequest {
    pub name: String,
    pub scopes: Vec<String>,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub allowed_networks: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedApiToken {
    /// Shown once upon creation; never stored in plaintext.
    pub token: String,
    #[serde(flatten)]
    pub info: ApiTokenInfo,
}

#[derive(Debug, Clone)]
pub struct AuthenticatedApiToken {
    pub token_id: i64,
    pub token_name: String,
    pub actor: Actor,
    pub scopes: ScopeSet,
}

#[derive(Debug, Clone)]
pub struct AuthService {
    db: Db,
    users: UsersRepo,
    sessions: SessionsRepo,
    stream_secret: Arc<[u8; 32]>,
    subsonic_logins: Arc<std::sync::Mutex<SubsonicLogins>>,
}

/// Subsonic passwords accepted recently: SHA-256 of `username\0password` → the user, what it
/// was checked against (see `check_password`), and when it stops counting.
type SubsonicLogins = std::collections::HashMap<[u8; 32], (UserId, String, i64)>;

/// The wait that lets a refusal end on a whole second, so the time tells little about what was
/// checked. Never past the seventh second: the apps stop waiting after eight.
fn wait_before_refusing(elapsed: std::time::Duration) -> std::time::Duration {
    std::time::Duration::from_secs((elapsed.as_secs() + 1).min(7)).saturating_sub(elapsed)
}

/// How long an accepted Subsonic password is remembered.
const SUBSONIC_LOGIN_TTL_MS: i64 = 10 * 60 * 1000;
/// Most remembered Subsonic passwords; older ones are dropped first.
const SUBSONIC_LOGINS_MAX: usize = 256;

impl AuthService {
    pub fn new(db: Db) -> Self {
        // Without randomness nobody can sign in either, and a fixed key would let anyone sign links.
        #[expect(clippy::expect_used, reason = "the server must not run with a key others know")]
        let secret = mbl_auth::new_secret_key().expect("the system gives no random numbers");
        Self {
            users: UsersRepo::new(db.clone()),
            sessions: SessionsRepo::new(db.clone()),
            db,
            stream_secret: Arc::new(secret),
            subsonic_logins: Arc::default(),
        }
    }

    /// Signs in a Subsonic client, which sends the user name and password with every request.
    /// Accounts with two-step sign-in (TOTP or email codes) are refused, since Subsonic has no
    /// field for a code, and so are admins away from home (`is_wan`), who need TOTP. The actor
    /// is the user's own, with library permissions and age limit.
    ///
    /// An accepted password is remembered for ten minutes against the stored hash, so the
    /// next requests skip Argon2 and a changed password stops working at once. For an account
    /// in the LDAP directory, a password changed there works until the ten minutes are over.
    /// `before_check` runs before a password is checked for real (the caller's rate limit).
    pub async fn subsonic_actor(
        &self,
        username: &str,
        password: &str,
        is_wan: bool,
        before_check: impl FnOnce() -> Result<()>,
    ) -> Result<Actor> {
        use sha2::{Digest, Sha256};
        let username = username.trim();
        let key: [u8; 32] = Sha256::new()
            .chain_update(username)
            .chain_update([0])
            .chain_update(password)
            .finalize()
            .into();
        let remembered = {
            let logins =
                self.subsonic_logins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            logins.get(&key).cloned()
        };
        let remembered = match remembered {
            Some((id, proof, until)) if until > now_ms() => {
                self.still_proven(username, id, &proof).await?
            }
            _ => None,
        };
        let user = match remembered {
            Some(user) => user,
            None => {
                before_check()?;
                let (user, proof) =
                    self.check_password(username, password).await.map_err(|(error, _)| error)?;
                let now = now_ms();
                let mut logins =
                    self.subsonic_logins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                logins.retain(|_, (_, _, until)| *until > now);
                if logins.len() >= SUBSONIC_LOGINS_MAX
                    && let Some(oldest) =
                        logins.iter().min_by_key(|(_, (_, _, until))| *until).map(|(k, _)| *k)
                {
                    logins.remove(&oldest);
                }
                logins.insert(key, (user.id, proof, now + SUBSONIC_LOGIN_TTL_MS));
                user
            }
        };
        let totp = access::has_user_totp(&self.db, user.id).await?;
        let email_codes = crate::email::EmailService::new(self.db.clone())
            .login_code_address(user.id)
            .await?
            .is_some();
        if totp || email_codes {
            return Err(Error::Unauthorized);
        }
        if user.is_admin && is_wan {
            return Err(Error::Forbidden);
        }
        access::actor_for_user(&self.db, user.id).await?.ok_or(Error::Unauthorized)
    }

    /// Whether a password accepted a moment ago still counts: the account's password, or the
    /// directory's settings, are the same as then.
    async fn still_proven(&self, username: &str, id: UserId, proof: &str) -> Result<Option<User>> {
        if let Some((settings, _)) = LdapService::new(self.db.clone()).tied(id).await? {
            if LdapService::fingerprint(&settings) != proof {
                return Ok(None);
            }
            return self.users.get(id).await;
        }
        let creds = self.users.get_credentials(username).await?;
        Ok(creds.filter(|(user, hash)| user.id == id && hash == proof).map(|(user, _)| user))
    }

    /// The account a name and password belong to, and what proved it (the stored hash, or the
    /// directory's settings). A failure carries a reason only when it tells nothing about
    /// whether the name exists.
    ///
    /// An account of MBL's own is checked against its Argon2 hash; when that fails, and for
    /// accounts tied to the LDAP directory and names MBL does not know, the directory is
    /// asked. All failures take the same steps and, with a directory, end on a whole second,
    /// so the time does not tell them apart.
    async fn check_password(
        &self,
        username: &str,
        password: &str,
    ) -> std::result::Result<(User, String), (Error, Option<&'static str>)> {
        let plain = |error: Error| (error, None);
        let started = std::time::Instant::now();
        let ldap = LdapService::new(self.db.clone());
        let directory = ldap.active().await.map_err(plain)?;
        let creds = self.users.get_credentials(username).await.map_err(plain)?;
        let creds = match (&directory, creds) {
            // The password of a tied account is the directory's, never the one stored here.
            (Some(_), Some((user, hash))) => {
                let tied = ldap.tied(user.id).await.map_err(plain)?.is_some();
                (!tied).then_some((user, hash))
            }
            (_, creds) => creds,
        };
        let hash =
            creds.as_ref().map_or_else(|| mbl_auth::dummy_hash().to_owned(), |(_, h)| h.clone());
        let candidate = password.to_owned();
        let ok = blocking(move || Ok(mbl_auth::verify_password(&candidate, &hash)))
            .await
            .map_err(plain)?;
        if let Some(creds) = creds.filter(|_| ok) {
            return Ok(creds);
        }
        let Some(settings) = directory else {
            return Err(plain(Error::Unauthorized));
        };
        match ldap.sign_in(&settings, username, password).await {
            Ok(user) => Ok((user, LdapService::fingerprint(&settings))),
            Err(refused) => {
                tokio::time::sleep(wait_before_refusing(started.elapsed())).await;
                Err((Error::Unauthorized, refused.reason()))
            }
        }
    }

    pub async fn needs_setup(&self) -> Result<bool> {
        Ok(self.users.count().await? == 0)
    }

    /// Create the first admin and log them in. Fails with `Conflict` once any user exists.
    pub async fn setup(
        &self,
        username: &str,
        password: &str,
        display_name: Option<&str>,
        device: &DeviceInfo,
    ) -> Result<LoginResult> {
        let username = validate::username(username)?;
        validate::password(password)?;
        let display_name = validate::display_name(display_name, &username)?;
        if !self.needs_setup().await? {
            return Err(Error::Conflict("setup already completed".into()));
        }

        let password = password.to_owned();
        let hash = blocking(move || mbl_auth::hash_password(&password)).await?;
        let new_user = NewUser {
            username: &username,
            display_name: &display_name,
            password_hash: &hash,
            is_admin: true,
        };
        let id = self
            .users
            .insert_first_admin(&new_user, now_ms())
            .await?
            .ok_or_else(|| Error::Conflict("setup already completed".into()))?;
        let user = self.users.get(id).await?.ok_or(Error::NotFound)?;
        tracing::info!(user_id = %id, "initial admin created");
        self.start_session(user, device).await
    }

    pub async fn login(
        &self,
        username: &str,
        password: &str,
        device: &DeviceInfo,
    ) -> Result<LoginResult> {
        self.login_with_options(username, password, None, device, false).await
    }

    pub async fn login_with_options(
        &self,
        username: &str,
        password: &str,
        totp_code: Option<&str>,
        device: &DeviceInfo,
        is_wan: bool,
    ) -> Result<LoginResult> {
        self.login_explained(username, password, totp_code, device, is_wan)
            .await
            .map_err(|(error, _)| error)
    }

    /// Like [`Self::login_with_options`], but a failure that happens after the password was
    /// accepted carries a reason the client may show (`totp_required`, `totp_invalid`,
    /// `totp_unreadable`, `admin_totp_setup_required`, `directory_not_allowed`, `directory_no_account`). Before the
    /// password is correct nothing is revealed about the name; `directory_unavailable` is said
    /// for every name when the LDAP directory does not work.
    pub async fn login_explained(
        &self,
        username: &str,
        password: &str,
        totp_code: Option<&str>,
        device: &DeviceInfo,
        is_wan: bool,
    ) -> std::result::Result<LoginResult, (Error, Option<&'static str>)> {
        let plain = |error: Error| (error, None);
        let (user, _) = self.check_password(username.trim(), password).await?;

        // Check TOTP 2FA
        let totp_info = access::get_user_totp(&self.db, user.id).await.map_err(|error| {
            let unreadable = matches!(error, Error::Unavailable(_));
            (error, unreadable.then_some("totp_unreadable"))
        })?;
        let (totp_secret, totp_enabled) = totp_info.unwrap_or((None, false));

        // M6.3: Admins on WAN connections require TOTP 2FA
        if user.is_admin && is_wan && !totp_enabled {
            return Err((Error::Forbidden, Some("admin_totp_setup_required")));
        }

        if totp_enabled {
            let Some(secret) = totp_secret else {
                return Err(plain(Error::Internal("TOTP enabled but secret missing".into())));
            };
            let candidate_code = totp_code.map(str::trim).filter(|code| !code.is_empty());
            let Some(candidate_code) = candidate_code else {
                return Err((Error::Unauthorized, Some("totp_required")));
            };
            let now_secs = (now_ms() / 1000) as u64;
            if !mbl_auth::totp::verify_code(&secret, candidate_code, now_secs) {
                return Err((Error::Unauthorized, Some("totp_invalid")));
            }
        } else {
            // Sign-in codes by email, for accounts without an authenticator app. The code goes
            // in the same field as a TOTP code; without one, a code is sent.
            let email = crate::email::EmailService::new(self.db.clone());
            if let Some(address) = email.login_code_address(user.id).await.map_err(plain)? {
                match totp_code.map(str::trim).filter(|code| !code.is_empty()) {
                    None => {
                        email.send_login_code(user.id, &address).await.map_err(plain)?;
                        return Err((Error::Unauthorized, Some("email_code_sent")));
                    }
                    Some(code) => {
                        if !email.check_login_code(user.id, code).await.map_err(plain)? {
                            return Err((Error::Unauthorized, Some("email_code_invalid")));
                        }
                    }
                }
            }
        }

        self.start_session(user, device).await.map_err(plain)
    }

    /// Issue a new session token for an already-authenticated user (used by Quick-Connect in M5.8).
    pub async fn create_session_for_user(
        &self,
        user_id: UserId,
        device: &DeviceInfo,
    ) -> Result<String> {
        let user = self.users.get(user_id).await?.ok_or(Error::NotFound)?;
        let res = self.start_session(user, device).await?;
        Ok(res.token)
    }

    async fn start_session(&self, user: User, device: &DeviceInfo) -> Result<LoginResult> {
        let token = mbl_auth::new_token()?;
        let now = now_ms();
        let session_id = self
            .sessions
            .insert(&NewSession {
                user_id: user.id,
                token_hash: &token.hash,
                device_name: device.device_name.as_deref(),
                client_name: device.client_name.as_deref(),
                now,
                expires_at: now + SESSION_TTL_MS,
            })
            .await?;
        let must_change_password =
            mbl_db::repo::password_resets::must_change(&self.db, user.id).await?;
        Ok(LoginResult { token: token.value, session_id, user, must_change_password })
    }

    /// Switch this device from the current session to a managed profile (Netflix-style).
    ///
    /// Only managed profiles can be entered this way, with their PIN when one is set; full
    /// accounts sign in with their password. The current session ends, so switching back to a
    /// parent account always needs that account's password.
    pub async fn switch_profile(
        &self,
        current: &Authenticated,
        target: UserId,
        pin: Option<&str>,
        device: &DeviceInfo,
    ) -> Result<LoginResult> {
        if target == current.actor.user_id {
            return Err(Error::Validation("This profile is already active".into()));
        }
        let security =
            access::get_user_security_info(&self.db, target).await?.ok_or(Error::NotFound)?;
        let user = self.users.get(target).await?.ok_or(Error::NotFound)?;
        // Managed profiles switch freely or with their PIN. Other non-admin accounts can be
        // reached with a PIN the administrator has set; administrators always use the password.
        let pin_account = security.has_pin && !user.is_admin;
        if !security.is_managed && !pin_account {
            return Err(Error::Validation(
                "This account signs in with its password, not a profile PIN".into(),
            ));
        }
        if let Some(hash) = access::get_user_pin_hash(&self.db, target).await? {
            let candidate = pin.unwrap_or_default().to_owned();
            let ok = blocking(move || Ok(mbl_auth::verify_pin(&candidate, &hash))).await?;
            if !ok {
                return Err(Error::Validation("Incorrect PIN".into()));
            }
        }
        let result = self.start_session(user, device).await?;
        self.sessions.delete(current.session_id).await?;
        tracing::info!(from = %current.actor.user_id, to = %target, "profile switched");
        Ok(result)
    }

    /// Resolve a bearer/cookie session token to an actor. Expired or unknown tokens are `Unauthorized`.
    pub async fn authenticate(&self, token: &str) -> Result<Authenticated> {
        let hash = mbl_auth::hash_token(token);
        let session = self.sessions.find_by_token_hash(&hash).await?.ok_or(Error::Unauthorized)?;
        let now = now_ms();
        if session.expires_at <= now {
            self.sessions.delete(session.id).await?;
            return Err(Error::Unauthorized);
        }
        if now - session.last_seen_at >= TOUCH_INTERVAL_MS {
            self.sessions.touch(session.id, now, now + SESSION_TTL_MS).await?;
        }
        let (library_access, is_managed, content_rating_ceiling) =
            self.resolve_actor_permissions(session.user_id, session.is_admin).await?;
        Ok(Authenticated {
            actor: Actor {
                user_id: session.user_id,
                is_admin: session.is_admin,
                library_access,
                is_managed,
                content_rating_ceiling,
            },
            session_id: session.id,
        })
    }

    pub async fn logout(&self, session_id: SessionId) -> Result<()> {
        self.sessions.delete(session_id).await?;
        Ok(())
    }

    pub async fn list_sessions(&self, actor: &Actor) -> Result<Vec<SessionInfo>> {
        self.sessions.list_for_user(actor.user_id).await
    }

    /// Revoke one of the actor's own sessions.
    pub async fn revoke_session(&self, actor: &Actor, id: SessionId) -> Result<()> {
        if self.sessions.delete_for_user(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }

    pub async fn me(&self, actor: &Actor) -> Result<User> {
        self.users.get(actor.user_id).await?.ok_or(Error::Unauthorized)
    }

    pub async fn purge_expired_sessions(&self) -> Result<u64> {
        self.sessions.delete_expired(now_ms()).await
    }

    /// Create a scoped API token (`POST /api/v1/auth/tokens`).
    /// Scopes are capped by the user's own rights; non-admins cannot get `admin`, `users`, or `remote`.
    pub async fn create_api_token(
        &self,
        actor: &Actor,
        req: CreateApiTokenRequest,
    ) -> Result<CreatedApiToken> {
        let name = req.name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(Error::Validation("token name must be 1..=100 characters".into()));
        }

        let scope_set = ScopeSet::parse_list(&req.scopes)?;
        scope_set.validate_for_user(actor.is_admin)?;

        let allowed_networks = validate_allowed_networks(req.allowed_networks.as_deref())?;
        let now = now_ms();
        if let Some(exp) = req.expires_at
            && exp <= now
        {
            return Err(Error::Validation("expiresAt must be in the future".into()));
        }

        let minted = new_api_token()?;
        let scopes_json = serde_json::to_string(&scope_set.to_strings())
            .map_err(|e| Error::Internal(Box::new(e)))?;
        let networks_json =
            serde_json::to_string(&allowed_networks).map_err(|e| Error::Internal(Box::new(e)))?;

        let info = mcp::insert_token(
            &self.db,
            &NewApiToken {
                user_id: actor.user_id,
                name,
                token_hash: &minted.hash,
                scopes_json: &scopes_json,
                allowed_networks_json: &networks_json,
                created_at: now,
                expires_at: req.expires_at,
            },
        )
        .await?;

        Ok(CreatedApiToken { token: minted.value, info })
    }

    /// List active API tokens owned by `actor.user_id` (`GET /api/v1/auth/tokens`).
    pub async fn list_api_tokens(&self, actor: &Actor) -> Result<Vec<ApiTokenInfo>> {
        mcp::list_tokens_for_user(&self.db, actor.user_id).await
    }

    /// List all API tokens across all users (`GET /api/v1/auth/tokens?all=true`, admin only).
    pub async fn list_all_api_tokens(&self, actor: &Actor) -> Result<Vec<ApiTokenInfo>> {
        actor.require_admin()?;
        mcp::list_all_tokens(&self.db).await
    }

    /// Revoke an API token (`DELETE /api/v1/auth/tokens/{id}`).
    pub async fn revoke_api_token(&self, actor: &Actor, id: i64) -> Result<()> {
        if mcp::revoke_token(&self.db, actor.user_id, actor.is_admin, id, now_ms()).await? {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }

    /// Authenticate a bearer token against `api_tokens`, verifying expiry, revocation, and network allowlist.
    /// Returns `Ok(None)` if the hash is not in `api_tokens` (allowing fallback to session tokens).
    pub async fn authenticate_api_token(
        &self,
        token: &str,
        network: &str,
    ) -> Result<Option<AuthenticatedApiToken>> {
        let hash = mbl_auth::hash_token(token);
        let Some(row) = mcp::find_by_token_hash(&self.db, &hash).await? else {
            return Ok(None);
        };
        let now = now_ms();
        if row.revoked_at.is_some() || row.expires_at.is_some_and(|exp| exp <= now) {
            return Err(Error::Unauthorized);
        }
        if !row.allowed_networks.iter().any(|n| n.eq_ignore_ascii_case(network)) {
            return Err(Error::Forbidden);
        }
        let scopes = ScopeSet::parse_list(&row.scopes)?.capped_for_user(row.is_admin);
        if scopes.is_empty() {
            return Err(Error::Forbidden);
        }
        if row.last_used_at.is_none_or(|last| now - last >= 60_000) {
            let _ = mcp::touch_token(&self.db, row.id, now).await;
        }
        let (library_access, is_managed, content_rating_ceiling) =
            self.resolve_actor_permissions(row.user_id, row.is_admin).await?;
        Ok(Some(AuthenticatedApiToken {
            token_id: row.id,
            token_name: row.name,
            actor: Actor {
                user_id: row.user_id,
                is_admin: row.is_admin,
                library_access,
                is_managed,
                content_rating_ceiling,
            },
            scopes,
        }))
    }

    /// Mint a 6-hour HMAC-signed `?token=` scoped to `actor.user_id` and `part_id`.
    pub fn sign_stream_token(&self, actor: &Actor, part_id: PartId) -> String {
        self.sign_stream_token_with_ttl(actor.user_id, part_id, STREAM_TOKEN_TTL_MS)
    }

    /// Mint a signed `?token=` with a custom TTL in milliseconds.
    pub fn sign_stream_token_with_ttl(
        &self,
        user_id: UserId,
        part_id: PartId,
        ttl_ms: i64,
    ) -> String {
        mbl_auth::sign_stream_token(
            &self.stream_secret,
            StreamTokenClaims { user_id, part_id, expires_at_ms: now_ms().saturating_add(ttl_ms) },
        )
    }

    /// A token that lets a Cast receiver read the comments of one companion session (8 h).
    pub fn sign_companion_receiver_token(&self, actor: &Actor, session_id: &str) -> (String, i64) {
        let expires_at_ms = now_ms().saturating_add(8 * 60 * 60 * 1000);
        let token = mbl_auth::sign_scoped_token(
            &self.stream_secret,
            &format!("companion:{session_id}"),
            actor.user_id,
            expires_at_ms,
        );
        (token, expires_at_ms)
    }

    /// The person a companion receiver token was made for, with their current permissions.
    pub async fn authenticate_companion_receiver_token(
        &self,
        token: &str,
        session_id: &str,
    ) -> Result<Actor> {
        let user_id = mbl_auth::verify_scoped_token(
            &self.stream_secret,
            token,
            &format!("companion:{session_id}"),
            now_ms(),
        )?;
        let user = self.users.get(user_id).await?.ok_or(Error::Unauthorized)?;
        let (library_access, is_managed, content_rating_ceiling) =
            self.resolve_actor_permissions(user.id, user.is_admin).await?;
        Ok(Actor {
            user_id: user.id,
            is_admin: user.is_admin,
            library_access,
            is_managed,
            content_rating_ceiling,
        })
    }

    /// Verify a signed `?token=` for `part_id` and resolve the owning user to an [`Actor`].
    pub async fn authenticate_stream_token(&self, token: &str, part_id: PartId) -> Result<Actor> {
        let claims = mbl_auth::verify_stream_token(&self.stream_secret, token, part_id, now_ms())?;
        let user = self.users.get(claims.user_id).await?.ok_or(Error::Unauthorized)?;
        let (library_access, is_managed, content_rating_ceiling) =
            self.resolve_actor_permissions(user.id, user.is_admin).await?;
        Ok(Actor {
            user_id: user.id,
            is_admin: user.is_admin,
            library_access,
            is_managed,
            content_rating_ceiling,
        })
    }

    pub async fn resolve_actor_permissions(
        &self,
        user_id: UserId,
        is_admin: bool,
    ) -> Result<(LibraryAccess, bool, Option<String>)> {
        if is_admin {
            return Ok((LibraryAccess::All, false, None));
        }
        let actor = mbl_db::repo::access::actor_for_user(&self.db, user_id)
            .await?
            .ok_or(Error::Unauthorized)?;
        Ok((actor.library_access, actor.is_managed, actor.content_rating_ceiling))
    }

    // -------------------------------------------------------------------------
    // Invites (M6.2)
    // -------------------------------------------------------------------------

    pub async fn create_invite(
        &self,
        actor: &Actor,
        req: CreateInviteRequest,
    ) -> Result<InviteRow> {
        actor.require_admin()?;
        let random_token = mbl_auth::new_token()?;
        let code = format!("mbl_inv_{}", &random_token.value[..16]);
        let ttl_ms = i64::from(req.ttl_hours.clamp(1, 720)) * 3600 * 1000;
        let expires_at = now_ms().saturating_add(ttl_ms);

        let row = invites::create_invite(
            &self.db,
            &code,
            actor.user_id,
            &req.library_ids,
            req.content_rating_ceiling.as_deref(),
            expires_at,
        )
        .await?;
        tracing::info!(invite_id = row.id, by = %actor.user_id, "share invite created");
        Ok(row)
    }

    pub async fn list_invites(&self, actor: &Actor) -> Result<Vec<InviteRow>> {
        actor.require_admin()?;
        invites::list_invites(&self.db).await
    }

    pub async fn delete_invite(&self, actor: &Actor, id: i64) -> Result<()> {
        actor.require_admin()?;
        if invites::delete_invite(&self.db, id).await? { Ok(()) } else { Err(Error::NotFound) }
    }

    pub async fn inspect_invite(&self, code: &str) -> Result<InviteRow> {
        let invite = invites::get_invite_by_code(&self.db, code).await?.ok_or(Error::NotFound)?;
        if invite.used_at.is_some() || invite.expires_at <= now_ms() {
            return Err(Error::NotFound);
        }
        Ok(invite)
    }

    pub async fn register_invite(
        &self,
        req: RegisterInviteRequest,
        device: &DeviceInfo,
    ) -> Result<LoginResult> {
        let invite = invites::get_invite_by_code(&self.db, &req.code)
            .await?
            .ok_or_else(|| Error::Validation("invalid or expired invite code".into()))?;

        let now = now_ms();
        if invite.used_at.is_some() || invite.expires_at <= now {
            return Err(Error::Validation("invite code has already been used or expired".into()));
        }

        let username = validate::username(&req.username)?;
        validate::password(&req.password)?;
        let display_name = validate::display_name(req.display_name.as_deref(), &username)?;

        let password = req.password;
        let hash = blocking(move || mbl_auth::hash_password(&password)).await?;
        let new_user = NewUser {
            username: &username,
            display_name: &display_name,
            password_hash: &hash,
            is_admin: false,
        };

        let user_id =
            invites::register_with_invite(&self.db, &req.code, &new_user, now_ms()).await?;

        let user = self.users.get(user_id).await?.ok_or(Error::NotFound)?;
        tracing::info!(user_id = %user_id, "registered new user via invite");
        self.start_session(user, device).await
    }

    // -------------------------------------------------------------------------
    // TOTP 2FA (M6.3)
    // -------------------------------------------------------------------------

    pub async fn totp_setup(&self, actor: &Actor) -> Result<TotpSetup> {
        let secret = mbl_auth::totp::generate_secret()?;
        let user = self.users.get(actor.user_id).await?.ok_or(Error::NotFound)?;
        if !access::begin_user_totp_setup(&self.db, actor.user_id, &secret).await? {
            return Err(Error::Conflict(
                "TOTP is already enabled; disable it before replacing it".into(),
            ));
        }

        let uri = mbl_auth::totp::otpauth_uri(&secret, &user.username, "MBL");
        Ok(TotpSetup { secret, uri })
    }

    pub async fn totp_verify(&self, actor: &Actor, code: &str) -> Result<bool> {
        let totp = access::get_user_totp(&self.db, actor.user_id).await?.ok_or(Error::NotFound)?;
        let (Some(secret), _) = totp else {
            return Err(Error::Validation("no pending TOTP setup for user".into()));
        };

        let now_secs = (now_ms() / 1000) as u64;
        if mbl_auth::totp::verify_code(&secret, code, now_secs) {
            access::set_user_totp(&self.db, actor.user_id, Some(&secret), true).await?;
            tracing::info!(user_id = %actor.user_id, "TOTP 2FA successfully enabled");
            Ok(true)
        } else {
            Ok(false)
        }
    }

    // -------------------------------------------------------------------------
    // Tailscale Identity Login (M6.7)
    // -------------------------------------------------------------------------

    pub async fn login_tailscale(
        &self,
        identity: TailscaleAuthIdentity,
        device: &DeviceInfo,
    ) -> Result<LoginResult> {
        let enabled = get_remote_setting(&self.db, "tailscale_auth_enabled")
            .await?
            .map(|s| s == "true" || s == "1")
            .unwrap_or(false);

        if !enabled {
            return Err(Error::Forbidden);
        }

        let username = identity.login_name.trim();
        let user = match self.users.get_credentials(username).await? {
            Some((u, _)) => u,
            None => {
                // Auto-provision a non-admin account for the verified Tailscale user
                let dummy_pass = mbl_auth::new_token()?.value;
                let hash = blocking(move || mbl_auth::hash_password(&dummy_pass)).await?;
                let new_user = NewUser {
                    username,
                    display_name: &identity.display_name,
                    password_hash: &hash,
                    is_admin: false,
                };
                let id = self.users.insert(&new_user, now_ms()).await?;
                self.users.get(id).await?.ok_or(Error::NotFound)?
            }
        };

        tracing::info!(user_id = %user.id, tailscale_login = %username, "Tailscale identity login succeeded");
        self.start_session(user, device).await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    #[test]
    fn refusals_end_on_a_whole_second_but_never_after_the_seventh() {
        for (elapsed, answered) in [
            (0, 1000),
            (300, 1000),
            (1000, 2000),
            (5900, 6000),
            (6100, 7000),
            (7000, 7000),
            (7400, 7400),
        ] {
            let elapsed = Duration::from_millis(elapsed);
            let total = elapsed + super::wait_before_refusing(elapsed);
            assert_eq!(total, Duration::from_millis(answered), "{elapsed:?}");
        }
    }
}
