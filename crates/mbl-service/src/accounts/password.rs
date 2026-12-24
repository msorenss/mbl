//! Password resets by an administrator, changing one's own password, and turning off 2FA.
//!
//! An administrator either sets a temporary password (the user is asked for a new one at the
//! next sign-in) or creates a one-time reset link valid for 24 hours. Every password change
//! signs the account out elsewhere. Turning off 2FA needs the password or a current code;
//! an administrator can turn it off for someone who lost their authenticator.
use mbl_core::{Actor, Error, Result, SessionId, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::access;
use mbl_db::repo::password_resets;
use mbl_db::repo::users::UsersRepo;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::ldap::LdapService;
use crate::{blocking, validate};

/// How long a reset link works.
const LINK_HOURS: i64 = 24;

#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminPasswordReset {
    /// A temporary password the user must change at the next sign-in. Leave it out to get a
    /// one-time reset link instead.
    #[serde(default)]
    pub temporary_password: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminPasswordResetResult {
    /// The code for `/reset/<code>`; shown once. Absent when a temporary password was set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasswordResetInfo {
    pub username: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewPasswordRequest {
    pub password: String,
}

/// Proof for turning off 2FA: the account password or a current code.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DisableTotpRequest {
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PasswordService {
    db: Db,
    users: UsersRepo,
}

impl PasswordService {
    pub fn new(db: Db) -> Self {
        Self { users: UsersRepo::new(db.clone()), db }
    }

    async fn hash(password: &str) -> Result<String> {
        validate::password(password)?;
        let password = password.to_owned();
        blocking(move || mbl_auth::hash_password(&password)).await
    }

    async fn password_ok(&self, user: UserId, password: &str) -> Result<bool> {
        LdapService::new(self.db.clone()).own_password_ok(user, password).await
    }

    async fn check_password_is_here(&self, user: UserId) -> Result<()> {
        LdapService::new(self.db.clone()).check_password_is_here(user).await
    }

    /// Whether the user must choose a new password.
    pub async fn must_change(&self, user: UserId) -> Result<bool> {
        password_resets::must_change(&self.db, user).await
    }

    /// An administrator resets someone else's password.
    pub async fn admin_reset(
        &self,
        actor: &Actor,
        user: UserId,
        req: AdminPasswordReset,
    ) -> Result<AdminPasswordResetResult> {
        actor.require_admin()?;
        if actor.user_id == user {
            return Err(Error::Validation("Change your own password on the Account page".into()));
        }
        self.users.get(user).await?.ok_or(Error::NotFound)?;
        self.check_password_is_here(user).await?;
        if let Some(temporary) = req.temporary_password {
            let hash = Self::hash(&temporary).await?;
            password_resets::set_password(&self.db, user, &hash, true).await?;
            tracing::info!(user_id = %user, by = %actor.user_id, "temporary password set");
            return Ok(AdminPasswordResetResult { code: None, expires_at: None });
        }
        let token = mbl_auth::new_token()?;
        let now = now_ms();
        let expires_at = now + LINK_HOURS * 3_600_000;
        password_resets::create(&self.db, user, &token.hash, actor.user_id, now, expires_at)
            .await?;
        tracing::info!(user_id = %user, by = %actor.user_id, "password reset link created");
        Ok(AdminPasswordResetResult { code: Some(token.value), expires_at: Some(expires_at) })
    }

    /// Who a reset link is for (shown on the reset page); unknown, used and expired links are
    /// all "not found".
    pub async fn reset_info(&self, code: &str) -> Result<PasswordResetInfo> {
        let (_, username, display_name) =
            password_resets::find(&self.db, &mbl_auth::hash_token(code.trim()), now_ms())
                .await?
                .ok_or(Error::NotFound)?;
        Ok(PasswordResetInfo { username, display_name })
    }

    /// Sets a new password through a reset link (once).
    pub async fn redeem(&self, code: &str, password: &str) -> Result<()> {
        let hash = Self::hash(password).await?;
        let user =
            password_resets::redeem(&self.db, &mbl_auth::hash_token(code.trim()), &hash, now_ms())
                .await?
                .ok_or(Error::NotFound)?;
        tracing::info!(user_id = %user, "password reset through a link");
        Ok(())
    }

    /// Changes one's own password; other devices are signed out, this one stays.
    pub async fn change_own(
        &self,
        actor: &Actor,
        session: SessionId,
        req: ChangePasswordRequest,
    ) -> Result<()> {
        self.check_password_is_here(actor.user_id).await?;
        if !self.password_ok(actor.user_id, &req.current_password).await? {
            return Err(Error::Validation("The current password is not right".into()));
        }
        if req.current_password == req.new_password {
            return Err(Error::Validation("Choose a password you have not used here".into()));
        }
        let hash = Self::hash(&req.new_password).await?;
        password_resets::change_own(&self.db, actor.user_id, &hash, session).await?;
        tracing::info!(user_id = %actor.user_id, "password changed");
        Ok(())
    }

    /// An administrator sets someone else's password (signs them out everywhere).
    pub async fn admin_set(&self, actor: &Actor, user: UserId, password: &str) -> Result<()> {
        actor.require_admin()?;
        self.check_password_is_here(user).await?;
        let hash = Self::hash(password).await?;
        password_resets::set_password(&self.db, user, &hash, false).await
    }

    /// Turns off one's own 2FA after checking the password or a current code.
    pub async fn disable_own_totp(&self, actor: &Actor, proof: DisableTotpRequest) -> Result<()> {
        let password = proof.password.as_deref().filter(|p| !p.is_empty());
        let code = proof.code.as_deref().map(str::trim).filter(|c| !c.is_empty());
        let ok = match (password, code) {
            (Some(p), _) => self.password_ok(actor.user_id, p).await?,
            (None, Some(c)) => {
                let (secret, enabled) =
                    access::get_user_totp(&self.db, actor.user_id).await?.unwrap_or((None, false));
                let now_secs = u64::try_from(now_ms() / 1000).unwrap_or(0);
                enabled && secret.is_some_and(|s| mbl_auth::totp::verify_code(&s, c, now_secs))
            }
            (None, None) => {
                return Err(Error::Validation(
                    "Enter your password or a code from your authenticator".into(),
                ));
            }
        };
        if !ok {
            return Err(Error::Validation("The password or code is not right".into()));
        }
        access::set_user_totp(&self.db, actor.user_id, None, false).await?;
        tracing::info!(user_id = %actor.user_id, "TOTP 2FA disabled");
        Ok(())
    }

    /// An administrator turns off 2FA for someone who lost their authenticator.
    pub async fn admin_disable_totp(&self, actor: &Actor, user: UserId) -> Result<()> {
        actor.require_admin()?;
        if actor.user_id == user {
            return Err(Error::Validation(
                "Turn off your own two-factor authentication on the Account page".into(),
            ));
        }
        self.users.get(user).await?.ok_or(Error::NotFound)?;
        access::set_user_totp(&self.db, user, None, false).await?;
        mbl_db::repo::email::set_two_factor(&self.db, user, false).await?;
        tracing::info!(user_id = %user, by = %actor.user_id, "TOTP 2FA disabled by an admin");
        Ok(())
    }
}
