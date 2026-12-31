//! Email: the server's SMTP settings, an address per account, password reset by email and
//! sign-in codes by email (a second factor for people without an authenticator app).
//!
//! Codes and reset links are stored only as SHA-256. A forgotten-password request answers the
//! same whether or not the account exists, so it cannot be used to find accounts.
use std::time::Duration;

use lettre::message::{Mailbox, header::ContentType};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use mbl_core::{Actor, Error, Result, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::email::{self as repo, CodePurpose};
use mbl_db::repo::password_resets;
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::users::UsersRepo;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::ldap::LdapService;

const KEY_HOST: &str = "smtp_host";
const KEY_PORT: &str = "smtp_port";
const KEY_SECURITY: &str = "smtp_security";
const KEY_USER: &str = "smtp_username";
const KEY_PASSWORD: &str = "smtp_password";
const KEY_FROM: &str = "smtp_from";
const KEY_FROM_NAME: &str = "smtp_from_name";
const KEY_LINK_BASE: &str = "email_link_base";

/// How long an emailed code works.
const CODE_MINUTES: i64 = 10;
/// How long a reset link sent by email works.
const RESET_LINK_MINUTES: i64 = 60;
/// At most one email of a kind per account this often.
const RESEND_SECONDS: i64 = 30;
/// At most one reset email per account this often.
const RESET_RESEND_SECONDS: i64 = 120;
const SEND_TIMEOUT: Duration = Duration::from_secs(20);

/// How the connection to the mail server is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SmtpSecurity {
    /// Plain connection upgraded with STARTTLS (usually port 587).
    #[default]
    Starttls,
    /// TLS from the start (usually port 465).
    Tls,
    /// No encryption; only for a mail relay on the same machine or network.
    None,
}

impl SmtpSecurity {
    fn parse(value: &str) -> Self {
        match value {
            "tls" => Self::Tls,
            "none" => Self::None,
            _ => Self::Starttls,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Starttls => "starttls",
            Self::Tls => "tls",
            Self::None => "none",
        }
    }
}

/// The SMTP settings as an admin sees them; the password is never returned.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmailSettings {
    /// A host and sender are set, so MBL can send email.
    pub configured: bool,
    pub host: String,
    pub port: u16,
    pub security: SmtpSecurity,
    pub username: String,
    pub has_password: bool,
    /// The sender address (`From`).
    pub from: String,
    pub from_name: String,
    /// The address of MBL that links in emails lead to; empty when none is chosen.
    #[serde(default)]
    pub link_base: String,
}

#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEmailSettings {
    #[serde(default)]
    pub host: String,
    /// Leave out for the usual port of the security choice (587, 465 or 25).
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub security: SmtpSecurity,
    #[serde(default)]
    pub username: String,
    /// New password; leave out to keep the stored one. A new `host` needs its password again.
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub from_name: String,
    /// The address of MBL for links in emails, such as `https://mbl.example.com`; empty for
    /// none, leave out to keep the stored one.
    #[serde(default)]
    pub link_base: Option<String>,
    /// Remove every SMTP setting (email stops).
    #[serde(default)]
    pub clear: bool,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestEmailRequest {
    /// Where to send the test message.
    pub to: String,
}

/// A user's email address as shown on their account page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyEmail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub verified: bool,
    /// Sign-in asks for a code sent to this address.
    pub two_factor: bool,
    /// The server can send email (an admin has set it up).
    pub available: bool,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetEmailRequest {
    /// The new address; empty or left out removes it.
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerifyEmailRequest {
    pub code: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmailTwoFactorRequest {
    pub enabled: bool,
    /// The account password, to prove it is the owner.
    pub password: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ForgotPasswordRequest {
    /// The username or the account's email address.
    pub login: String,
}

/// A clean email address, or an error a person can act on. Deliberately simple: one `@`, a
/// dot in the domain, no spaces or control characters, at most 254 characters.
pub fn clean_email(raw: &str) -> Result<String> {
    let email = raw.trim();
    let invalid = || Error::Validation("Enter a valid email address".into());
    if email.len() > 254 || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }
    let (local, domain) = email.split_once('@').ok_or_else(invalid)?;
    if local.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || email.contains(['<', '>', ',', ';', '"'])
    {
        return Err(invalid());
    }
    Ok(email.to_owned())
}

/// `scheme://host[:port]` of an address someone typed or pasted, without the page.
fn clean_link_base(raw: &str) -> Result<String> {
    let invalid =
        || Error::Validation("Enter MBL's address, such as https://mbl.example.com".into());
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() {
        return Err(invalid());
    }
    url.host_str().ok_or_else(invalid)?;
    Ok(url.origin().ascii_serialization())
}

/// The lower-case host of a base URL, without the brackets of IPv6.
fn host_of(base: &str) -> Option<String> {
    let host = reqwest::Url::parse(base).ok()?.host_str()?.to_ascii_lowercase();
    Some(host.trim_start_matches('[').trim_end_matches(']').to_owned())
}

/// What went wrong with the mail server, and what to do about it.
fn explain(error: &lettre::transport::smtp::Error, settings: &EmailSettings) -> Error {
    let code = error.status().map(|c| c.to_string());
    let text = match code.as_deref() {
        Some("530" | "534" | "535") => format!(
            "The mail server did not accept the username or password. Gmail, iCloud and Yahoo \
             need an app password. ({error})"
        ),
        Some(_) => format!("The mail server refused the message: {error}"),
        None if error.is_tls() => format!(
            "No secure connection to the mail server. Try the other choice under Security. \
             ({error})"
        ),
        None if error.is_client() => format!("The mail server refused the message: {error}"),
        None => format!(
            "No connection to {}:{}. Check the server name, the port and the security. ({error})",
            settings.host, settings.port
        ),
    };
    Error::External(text)
}

fn code_hash(code: &str) -> Vec<u8> {
    Sha256::digest(code.trim().as_bytes()).to_vec()
}

/// Six random digits.
fn new_code() -> Result<String> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(Error::internal)?;
    Ok(format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000))
}

/// The address with most of the local part hidden, e.g. `a•••@example.com`.
pub fn masked(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}•••@{domain}")
        }
        None => "•••".into(),
    }
}

#[derive(Debug, Clone)]
pub struct EmailService {
    db: Db,
    users: UsersRepo,
}

impl EmailService {
    pub fn new(db: Db) -> Self {
        Self { users: UsersRepo::new(db.clone()), db }
    }

    fn settings(&self) -> SettingsRepo {
        SettingsRepo::new(self.db.clone())
    }

    async fn stored(&self, key: &str) -> Result<Option<String>> {
        Ok(self.settings().get(key).await?.filter(|v| !v.is_empty()))
    }

    async fn read_settings(&self) -> Result<(EmailSettings, Option<String>)> {
        let security = SmtpSecurity::parse(&self.stored(KEY_SECURITY).await?.unwrap_or_default());
        let port = self
            .stored(KEY_PORT)
            .await?
            .and_then(|p| p.parse().ok())
            .unwrap_or_else(|| default_port(security));
        let host = self.stored(KEY_HOST).await?.unwrap_or_default();
        let from = self.stored(KEY_FROM).await?.unwrap_or_default();
        let password = self.stored(KEY_PASSWORD).await?;
        Ok((
            EmailSettings {
                configured: !host.is_empty() && !from.is_empty(),
                host,
                port,
                security,
                username: self.stored(KEY_USER).await?.unwrap_or_default(),
                has_password: password.is_some(),
                from,
                from_name: self.stored(KEY_FROM_NAME).await?.unwrap_or_default(),
                link_base: self.stored(KEY_LINK_BASE).await?.unwrap_or_default(),
            },
            password,
        ))
    }

    pub async fn get_settings(&self, actor: &Actor) -> Result<EmailSettings> {
        actor.require_admin()?;
        Ok(self.read_settings().await?.0)
    }

    pub async fn update_settings(
        &self,
        actor: &Actor,
        update: UpdateEmailSettings,
    ) -> Result<EmailSettings> {
        actor.require_admin()?;
        let repo = self.settings();
        if update.clear {
            for key in [
                KEY_HOST,
                KEY_PORT,
                KEY_SECURITY,
                KEY_USER,
                KEY_PASSWORD,
                KEY_FROM,
                KEY_FROM_NAME,
                KEY_LINK_BASE,
            ] {
                repo.delete(key).await?;
            }
            return self.get_settings(actor).await;
        }
        let host = update.host.trim();
        if host.is_empty()
            || host.len() > 253
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        {
            return Err(Error::Validation("Enter the mail server's host name".into()));
        }
        let from = clean_email(&update.from)
            .map_err(|_| Error::Validation("Enter a valid sender address".into()))?;
        let from_name = update.from_name.trim();
        if from_name.len() > 100 || from_name.chars().any(|c| c.is_control() || c == '"') {
            return Err(Error::Validation(
                "The sender name is too long or has odd characters".into(),
            ));
        }
        let link_base = match update.link_base.as_deref().map(str::trim) {
            Some("") => Some(String::new()),
            Some(raw) => Some(clean_link_base(raw)?),
            None => None,
        };
        let port = update.port.filter(|p| *p > 0).unwrap_or_else(|| default_port(update.security));
        // The stored password belongs to the server it was entered for.
        if self.stored(KEY_HOST).await?.is_some_and(|old| !old.eq_ignore_ascii_case(host)) {
            repo.delete(KEY_PASSWORD).await?;
        }
        repo.set(KEY_HOST, host).await?;
        repo.set(KEY_PORT, &port.to_string()).await?;
        repo.set(KEY_SECURITY, update.security.as_str()).await?;
        repo.set(KEY_USER, update.username.trim()).await?;
        if let Some(password) = update.password.filter(|p| !p.is_empty()) {
            repo.set(KEY_PASSWORD, &password).await?;
        }
        if update.username.trim().is_empty() {
            repo.delete(KEY_PASSWORD).await?;
        }
        repo.set(KEY_FROM, &from).await?;
        repo.set(KEY_FROM_NAME, from_name).await?;
        if let Some(link_base) = link_base {
            repo.set(KEY_LINK_BASE, &link_base).await?;
        }
        self.get_settings(actor).await
    }

    /// The address for a link in an email, or `None` when no trustworthy one is known.
    ///
    /// `requested` comes from the request, and whoever asks for a reset link chooses what it
    /// says: a foreign address there would send the account's owner, and the link's secret, to
    /// someone else. It is used only when it is this server's own address or name.
    pub async fn link_base(
        &self,
        requested: Option<&str>,
        tailnet_name: Option<&str>,
    ) -> Result<Option<String>> {
        let chosen = self.stored(KEY_LINK_BASE).await?;
        if let Some((base, host)) = requested.and_then(|base| Some((base, host_of(base)?))) {
            let known = match host.parse::<std::net::IpAddr>() {
                Ok(ip) => {
                    !ip.is_loopback()
                        && if_addrs::get_if_addrs()
                            .is_ok_and(|all| all.iter().any(|iface| iface.ip() == ip))
                }
                Err(_) => {
                    chosen.as_deref().and_then(host_of).is_some_and(|name| name == host)
                        || tailnet_name.is_some_and(|name| name.eq_ignore_ascii_case(&host))
                        || self
                            .stored("tls_hostnames")
                            .await?
                            .unwrap_or_default()
                            .split(',')
                            .any(|name| name.trim().eq_ignore_ascii_case(&host))
                }
            };
            if known {
                return Ok(Some(base.to_owned()));
            }
        }
        Ok(chosen)
    }

    /// Whether email can be sent.
    pub async fn available(&self) -> Result<bool> {
        Ok(self.read_settings().await?.0.configured)
    }

    /// Send a test message to `to`.
    pub async fn test(&self, actor: &Actor, to: &str) -> Result<()> {
        actor.require_admin()?;
        let to = clean_email(to)?;
        self.send(
            &to,
            "MBL test message",
            "This is a test message from MBL. Email works: password resets and sign-in codes \
             can be sent from this server.\n",
        )
        .await
    }

    /// Send a plain-text message.
    pub async fn send(&self, to: &str, subject: &str, body: &str) -> Result<()> {
        let (settings, password) = self.read_settings().await?;
        if !settings.configured {
            return Err(Error::Unavailable(
                "Email is not set up: an admin enters a mail server under Server settings".into(),
            ));
        }
        let from_name = if settings.from_name.is_empty() {
            "MBL".to_owned()
        } else {
            settings.from_name.clone()
        };
        let address = settings
            .from
            .parse()
            .map_err(|e| Error::Validation(format!("The sender address is not valid: {e}")))?;
        let from = Mailbox::new(Some(from_name), address);
        // Without an id of its own, a message is more likely to be taken for spam.
        let domain = settings.from.rsplit_once('@').map_or("localhost", |(_, domain)| domain);
        let id = format!("<{}@{domain}>", mbl_auth::new_token()?.value);
        let to_box: Mailbox =
            to.parse().map_err(|e| Error::Validation(format!("Not a valid address: {e}")))?;
        let message = Message::builder()
            .from(from)
            .to(to_box)
            .subject(subject)
            .message_id(Some(id))
            .header(ContentType::TEXT_PLAIN)
            .body(body.to_owned())
            .map_err(|e| Error::Validation(format!("Could not build the message: {e}")))?;
        let refused = |e: lettre::transport::smtp::Error| explain(&e, &settings);
        let builder = match settings.security {
            SmtpSecurity::Tls => {
                AsyncSmtpTransport::<Tokio1Executor>::relay(&settings.host).map_err(refused)?
            }
            SmtpSecurity::Starttls => {
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&settings.host)
                    .map_err(refused)?
            }
            SmtpSecurity::None => {
                AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&settings.host)
            }
        };
        let mut builder = builder.port(settings.port).timeout(Some(SEND_TIMEOUT));
        if !settings.username.is_empty() {
            builder = builder.credentials(Credentials::new(
                settings.username.clone(),
                password.unwrap_or_default(),
            ));
        }
        let transport = builder.build();
        tokio::time::timeout(SEND_TIMEOUT + Duration::from_secs(5), transport.send(message))
            .await
            .map_err(|_| Error::External("The mail server did not answer in time".into()))?
            .map_err(refused)?;
        tracing::info!(to = %masked(to), subject, "email sent");
        Ok(())
    }

    // ----- One's own address --------------------------------------------------------------

    pub async fn my_email(&self, actor: &Actor) -> Result<MyEmail> {
        let row = repo::get(&self.db, actor.user_id).await?;
        Ok(MyEmail {
            email: row.email,
            verified: row.verified,
            two_factor: row.two_factor,
            available: self.available().await?,
        })
    }

    /// Set (or remove) one's own address. A new address gets a confirmation code by email and
    /// is used only once confirmed.
    pub async fn set_my_email(&self, actor: &Actor, req: SetEmailRequest) -> Result<MyEmail> {
        let email = req.email.as_deref().map(str::trim).filter(|e| !e.is_empty());
        let Some(raw) = email else {
            repo::set(&self.db, actor.user_id, None, false).await?;
            return self.my_email(actor).await;
        };
        let email = clean_email(raw)?;
        let current = repo::get(&self.db, actor.user_id).await?;
        if current.verified
            && current.email.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(&email))
        {
            return self.my_email(actor).await;
        }
        if !self.available().await? {
            return Err(Error::Unavailable(
                "Email is not set up on this server yet: ask an admin".into(),
            ));
        }
        repo::set(&self.db, actor.user_id, Some(&email), false).await?;
        self.send_code(actor.user_id, CodePurpose::Verify, &email, false).await?;
        self.my_email(actor).await
    }

    /// Send a new confirmation code to one's unconfirmed address.
    pub async fn resend_verification(&self, actor: &Actor) -> Result<()> {
        let row = repo::get(&self.db, actor.user_id).await?;
        let email = row.email.filter(|_| !row.verified).ok_or_else(|| {
            Error::Validation("There is no address waiting to be confirmed".into())
        })?;
        self.send_code(actor.user_id, CodePurpose::Verify, &email, false).await
    }

    pub async fn verify_my_email(&self, actor: &Actor, code: &str) -> Result<MyEmail> {
        let email = repo::redeem_code(
            &self.db,
            actor.user_id,
            CodePurpose::Verify,
            &code_hash(code),
            now_ms(),
        )
        .await?
        .ok_or_else(|| Error::Validation("The code is wrong or has expired".into()))?;
        if !repo::mark_verified(&self.db, actor.user_id, &email).await? {
            return Err(Error::Validation("The address changed; ask for a new code".into()));
        }
        tracing::info!(user_id = %actor.user_id, "email address confirmed");
        self.my_email(actor).await
    }

    /// Turn sign-in codes by email on or off (needs the password and a confirmed address).
    pub async fn set_my_two_factor(
        &self,
        actor: &Actor,
        req: EmailTwoFactorRequest,
    ) -> Result<MyEmail> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        if !self.password_ok(actor.user_id, &req.password).await? {
            return Err(Error::Validation("The password is wrong".into()));
        }
        if req.enabled {
            let row = repo::get(&self.db, actor.user_id).await?;
            if row.email.is_none() || !row.verified {
                return Err(Error::Validation("Confirm your email address first".into()));
            }
            if !self.available().await? {
                return Err(Error::Unavailable("Email is not set up on this server".into()));
            }
        }
        repo::set_two_factor(&self.db, actor.user_id, req.enabled).await?;
        tracing::info!(user_id = %actor.user_id, enabled = req.enabled, "sign-in codes by email changed");
        self.my_email(actor).await
    }

    async fn password_ok(&self, user: UserId, password: &str) -> Result<bool> {
        LdapService::new(self.db.clone()).own_password_ok(user, password).await
    }

    /// An administrator sets (or removes) someone's address; it counts as confirmed.
    pub async fn admin_set_email(
        &self,
        actor: &Actor,
        user: UserId,
        req: SetEmailRequest,
    ) -> Result<()> {
        actor.require_admin()?;
        self.users.get(user).await?.ok_or(Error::NotFound)?;
        let email = match req.email.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
            Some(raw) => Some(clean_email(raw)?),
            None => None,
        };
        repo::set(&self.db, user, email.as_deref(), true).await?;
        tracing::info!(user_id = %user, by = %actor.user_id, "email address set by an admin");
        Ok(())
    }

    // ----- Codes ---------------------------------------------------------------------------

    /// Make and send a code. With `spaced`, a code made in the last [`RESEND_SECONDS`] is
    /// still valid and nothing new is sent (repeated sign-in attempts do not flood the inbox).
    async fn send_code(
        &self,
        user: UserId,
        purpose: CodePurpose,
        email: &str,
        spaced: bool,
    ) -> Result<()> {
        let now = now_ms();
        if let Some(last) = repo::last_code_at(&self.db, user, purpose).await?
            && now - last < RESEND_SECONDS * 1000
        {
            if spaced {
                return Ok(());
            }
            return Err(Error::Conflict("A code was just sent; wait half a minute".into()));
        }
        let code = new_code()?;
        repo::create_code(
            &self.db,
            user,
            purpose,
            email,
            &code_hash(&code),
            now,
            now + CODE_MINUTES * 60_000,
        )
        .await?;
        let (subject, body) = match purpose {
            CodePurpose::Verify => (
                "Confirm your email address for MBL",
                format!(
                    "Your code to confirm this address in MBL is:\n\n    {code}\n\n\
                     It works for {CODE_MINUTES} minutes. If you did not ask for it, ignore this \
                     message.\n"
                ),
            ),
            CodePurpose::Login => (
                "Your MBL sign-in code",
                format!(
                    "Your code to sign in to MBL is:\n\n    {code}\n\n\
                     It works for {CODE_MINUTES} minutes. If you did not try to sign in, someone \
                     knows your password: change it.\n"
                ),
            ),
        };
        self.send(email, subject, &body).await
    }

    /// Whether sign-in for `user` needs a code by email, and the address it goes to.
    pub async fn login_code_address(&self, user: UserId) -> Result<Option<String>> {
        let row = repo::get(&self.db, user).await?;
        Ok(row.email.filter(|_| row.two_factor && row.verified))
    }

    /// Send a sign-in code (at most one per half minute; a recent one stays valid).
    pub async fn send_login_code(&self, user: UserId, email: &str) -> Result<()> {
        self.send_code(user, CodePurpose::Login, email, true).await
    }

    /// Check a sign-in code (once; five wrong guesses end it).
    pub async fn check_login_code(&self, user: UserId, code: &str) -> Result<bool> {
        Ok(repo::redeem_code(&self.db, user, CodePurpose::Login, &code_hash(code), now_ms())
            .await?
            .is_some())
    }

    // ----- Forgotten password --------------------------------------------------------------

    /// Email a one-time reset link (valid an hour) to the account named by its username or
    /// confirmed address. Answers the same whether or not such an account exists; failures to
    /// send are logged, not returned, for the same reason.
    pub async fn forgot_password(&self, login: &str, base_url: &str) -> Result<()> {
        let login = login.trim();
        if login.is_empty() || login.len() > 254 {
            return Err(Error::Validation("Enter your username or email address".into()));
        }
        if !self.available().await? {
            return Err(Error::Unavailable(
                "This server cannot send email; ask an admin to reset your password".into(),
            ));
        }
        let user = match repo::user_by_verified_email(&self.db, login).await? {
            Some(user) => Some(user),
            None => self.users.get_credentials(login).await?.map(|(user, _)| user.id),
        };
        let Some(user) = user else {
            tracing::info!("password reset asked for an unknown account");
            return Ok(());
        };
        if LdapService::new(self.db.clone()).tied(user).await?.is_some() {
            tracing::info!(user_id = %user, "password reset asked, but the password is kept in the directory (LDAP)");
            return Ok(());
        }
        let row = repo::get(&self.db, user).await?;
        let Some(email) = row.email.filter(|_| row.verified) else {
            tracing::info!(user_id = %user, "password reset asked, but the account has no confirmed email");
            return Ok(());
        };
        let now = now_ms();
        if password_resets::last_created_at(&self.db, user)
            .await?
            .is_some_and(|last| now - last < RESET_RESEND_SECONDS * 1000)
        {
            tracing::info!(user_id = %user, "password reset asked again too soon");
            return Ok(());
        }
        let token = mbl_auth::new_token()?;
        password_resets::create(
            &self.db,
            user,
            &token.hash,
            user,
            now,
            now + RESET_LINK_MINUTES * 60_000,
        )
        .await?;
        let link = format!("{}/reset/{}", base_url.trim_end_matches('/'), token.value);
        let body = format!(
            "Someone (probably you) asked to reset the password of your MBL account.\n\n\
             Choose a new password here (the link works once, for {RESET_LINK_MINUTES} minutes):\n\n\
             {link}\n\nIf you did not ask for this, ignore this message: your password stays \
             as it is.\n"
        );
        let service = self.clone();
        tokio::spawn(async move {
            if let Err(error) = service.send(&email, "Reset your MBL password", &body).await {
                tracing::warn!(%error, user_id = %user, "the password reset email was not sent");
            }
        });
        Ok(())
    }
}

fn default_port(security: SmtpSecurity) -> u16 {
    match security {
        SmtpSecurity::Starttls => 587,
        SmtpSecurity::Tls => 465,
        SmtpSecurity::None => 25,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_checked_simply() {
        assert_eq!(clean_email(" anna@example.se ").unwrap(), "anna@example.se");
        for bad in [
            "anna",
            "anna@",
            "@example.se",
            "anna@example",
            "a b@x.se",
            "a@b@c.se",
            "a<b>@x.se",
            "a@.se",
        ] {
            assert!(clean_email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn link_addresses_keep_only_the_server() {
        let clean = |raw: &str| clean_link_base(raw).ok();
        assert_eq!(
            clean(" https://MBL.example.com:8443/admin/settings?x=1 ").as_deref(),
            Some("https://mbl.example.com:8443")
        );
        assert_eq!(clean("http://192.168.1.5:8420/").as_deref(), Some("http://192.168.1.5:8420"));
        for bad in ["mbl.example.com", "javascript:alert(1)", "https://a@evil.example", "ftp://x"] {
            assert_eq!(clean(bad), None, "{bad}");
        }
    }

    #[test]
    fn codes_are_six_digits_and_addresses_are_masked() {
        for _ in 0..50 {
            let code = new_code().unwrap();
            assert_eq!(code.len(), 6);
            assert!(code.chars().all(|c| c.is_ascii_digit()));
        }
        assert_eq!(masked("anna@example.se"), "a•••@example.se");
        assert_eq!(code_hash(" 123456 "), code_hash("123456"));
    }
}
