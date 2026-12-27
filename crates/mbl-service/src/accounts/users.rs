use std::collections::{BTreeMap, HashSet};

use mbl_core::{Actor, Error, LibraryId, Result, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::access;
use mbl_db::repo::access::UserSecurityInfo;
use mbl_db::repo::items::{SortField, SortOrder};
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::repo::sessions::SessionsRepo;
use mbl_db::repo::users::{
    HomeLayoutRequest, LibrarySort, NewUser, SubtitleStylePreferences, UpdateUserPreferences, User,
    UserPreferences, UsersRepo,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::ldap::LdapService;
use crate::{blocking, validate};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateUser {
    pub username: String,
    pub password: String,
    pub display_name: Option<String>,
    pub is_admin: bool,
    #[serde(default)]
    pub is_managed: bool,
    #[serde(default)]
    pub content_rating_ceiling: Option<String>,
    #[serde(default)]
    pub library_ids: Option<Vec<LibraryId>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUser {
    pub display_name: Option<String>,
    pub password: Option<String>,
    /// Required with `password` when users change their own.
    pub current_password: Option<String>,
    pub is_admin: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUserPermissionsRequest {
    pub is_managed: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_rating_patch")]
    pub content_rating_ceiling: Option<Option<String>>,
    pub library_ids: Option<Vec<LibraryId>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetPinRequest {
    /// 4-8 numeric digits, or null to remove PIN.
    pub pin: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerifyPinRequest {
    pub pin: String,
}

/// Self-service account deletion; the current password confirms intent.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteOwnAccountRequest {
    pub password: String,
}

// A missing field means unchanged; explicit JSON null removes the limit.
fn deserialize_rating_patch<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod permission_patch_tests {
    use super::*;
    #[tokio::test]
    async fn all_five_locales_are_persisted_and_unknown_locale_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let path = camino::Utf8Path::from_path(directory.path()).unwrap().join("preferences.db");
        let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
        let id = UsersRepo::new(db.clone())
            .insert(
                &NewUser {
                    username: "viewer",
                    display_name: "Viewer",
                    password_hash: "test",
                    is_admin: false,
                },
                now_ms(),
            )
            .await
            .unwrap();
        let service = UserService::new(db);
        let actor = Actor::user(id);
        for locale in VALID_LOCALES {
            let result = service
                .update_preferences(
                    &actor,
                    UpdateUserPreferences { locale: Some((*locale).into()), ..Default::default() },
                )
                .await
                .unwrap();
            assert_eq!(result.locale, *locale);
            assert_eq!(service.get_preferences(&actor).await.unwrap().locale, *locale);
        }
        assert!(
            service
                .update_preferences(
                    &actor,
                    UpdateUserPreferences { locale: Some("unknown".into()), ..Default::default() }
                )
                .await
                .is_err()
        );
        assert_eq!(
            service.get_preferences(&actor).await.unwrap().locale,
            *VALID_LOCALES.last().unwrap()
        );
    }

    #[test]
    fn rating_patch_distinguishes_omitted_null_and_value() {
        let absent: UpdateUserPermissionsRequest = serde_json::from_str("{}").unwrap();
        let cleared: UpdateUserPermissionsRequest =
            serde_json::from_str(r#"{"contentRatingCeiling":null}"#).unwrap();
        let limited: UpdateUserPermissionsRequest =
            serde_json::from_str(r#"{"contentRatingCeiling":"PG"}"#).unwrap();
        assert_eq!(absent.content_rating_ceiling, None);
        assert_eq!(cleared.content_rating_ceiling, Some(None));
        assert_eq!(limited.content_rating_ceiling, Some(Some("PG".into())));
    }
}

const VALID_THEMES: &[&str] = &["dark", "oled", "light", "high-contrast"];
const VALID_ACCENTS: &[&str] = &["amber", "indigo", "emerald", "rose", "cyan", "violet"];
const VALID_LOCALES: &[&str] = &[
    "en", "sv", "de", "fr", "es", "pt", "it", "nl", "pl", "tr", "ru", "uk", "ar", "hi", "zh", "ja",
    "ko", "id", "vi", "no", "tl", "ceb", "war",
];
const VALID_SUB_SIZES: &[&str] = &["sm", "md", "lg", "xl"];
const VALID_SUB_BACKGROUNDS: &[&str] = &["none", "dim", "solid"];
const VALID_SUB_COLORS: &[&str] = &["white", "yellow", "cyan"];
const VALID_SUB_FONTS: &[&str] = &["sans", "serif", "mono"];

#[derive(Debug, Clone)]
pub struct UserService {
    db: Db,
    users: UsersRepo,
    sessions: SessionsRepo,
}

/// What following the administrator groups of a sign-in provider did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdminChange {
    None,
    Changed,
    /// Should no longer be an administrator, but is the last one.
    LastAdminKept,
}

/// Gives or takes the administrator role as the groups at a sign-in provider (single sign-on
/// or LDAP) say, but never takes it from the last administrator.
pub(crate) async fn follow_admin_groups(
    users: &UsersRepo,
    user: UserId,
    want: bool,
) -> Result<AdminChange> {
    let current = users.get(user).await?.ok_or(Error::NotFound)?;
    if current.is_admin == want {
        return Ok(AdminChange::None);
    }
    if !want && users.count_admins().await? <= 1 {
        return Ok(AdminChange::LastAdminKept);
    }
    users.update_admin(user, want).await?;
    Ok(AdminChange::Changed)
}

/// How a user signs in, for the admin's user list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInDetails {
    pub two_factor: bool,
    pub email: Option<String>,
    pub email_verified: bool,
}

impl UserService {
    /// Two-factor and email state of a user (admin).
    pub async fn sign_in_details(&self, actor: &Actor, id: UserId) -> Result<SignInDetails> {
        actor.require_admin()?;
        let two_factor = mbl_db::repo::access::has_user_totp(&self.db, id).await?;
        let email = mbl_db::repo::email::get(&self.db, id).await?;
        Ok(SignInDetails { two_factor, email: email.email, email_verified: email.verified })
    }

    /// Signs a user out everywhere (admin); returns how many sessions ended.
    pub async fn revoke_all_sessions(&self, actor: &Actor, id: UserId) -> Result<u64> {
        actor.require_admin()?;
        self.sessions.delete_all_for_user(id).await
    }

    /// Signs someone else out on every device (admin); returns how many sessions ended. Their
    /// password and API tokens stay as they are.
    pub async fn sign_out_everywhere(&self, actor: &Actor, id: UserId) -> Result<u64> {
        actor.require_admin()?;
        if actor.user_id == id {
            return Err(Error::Validation("Sign out your own devices on the Account page".into()));
        }
        self.users.get(id).await?.ok_or(Error::NotFound)?;
        let ended = self.revoke_all_sessions(actor, id).await?;
        tracing::info!(user_id = %id, by = %actor.user_id, ended, "signed out everywhere by an admin");
        Ok(ended)
    }

    pub fn new(db: Db) -> Self {
        Self { users: UsersRepo::new(db.clone()), sessions: SessionsRepo::new(db.clone()), db }
    }

    pub async fn list(&self, actor: &Actor) -> Result<Vec<User>> {
        actor.require_admin()?;
        self.users.list().await
    }

    /// List household user profiles for the profile switcher (any authenticated user).
    /// Returns each user with `(is_managed, has_pin)`.
    pub async fn list_profiles(&self, _actor: &Actor) -> Result<Vec<(User, bool, bool)>> {
        let mut out = Vec::new();
        for user in self.users.list().await? {
            let security = access::get_user_security_info(&self.db, user.id).await?;
            let (managed, pin) = security.map_or((false, false), |s| (s.is_managed, s.has_pin));
            out.push((user, managed, pin));
        }
        Ok(out)
    }

    pub async fn get_preferences(&self, actor: &Actor) -> Result<UserPreferences> {
        self.users.get_preferences(actor.user_id).await?.ok_or(Error::NotFound)
    }

    pub async fn update_preferences(
        &self,
        actor: &Actor,
        patch: UpdateUserPreferences,
    ) -> Result<UserPreferences> {
        let mut prefs = self.get_preferences(actor).await?;
        if let Some(theme) = patch.theme {
            if !VALID_THEMES.contains(&theme.as_str()) {
                return Err(Error::Validation(format!("invalid theme: {theme}")));
            }
            prefs.theme = theme;
        }
        if let Some(accent) = patch.accent {
            if !VALID_ACCENTS.contains(&accent.as_str()) {
                return Err(Error::Validation(format!("invalid accent: {accent}")));
            }
            prefs.accent = accent;
        }
        if let Some(locale) = patch.locale {
            if !VALID_LOCALES.contains(&locale.as_str()) {
                return Err(Error::Validation(format!("invalid locale: {locale}")));
            }
            prefs.locale = locale;
        }
        if let Some(reduced_motion) = patch.reduced_motion {
            prefs.reduced_motion = reduced_motion;
        }
        if let Some(night_mode) = patch.night_mode {
            prefs.night_mode = night_mode;
        }
        if let Some(audio_offset_ms) = patch.audio_offset_ms {
            prefs.audio_offset_ms = audio_offset_ms.clamp(-10_000, 10_000);
        }
        if let Some(sub) = patch.subtitle_style {
            validate_subtitle_style(&sub)?;
            prefs.subtitle_style = sub;
        }
        if let Some(home_layout) = patch.home_layout {
            if home_layout.len() > 64 {
                return Err(Error::Validation("homeLayout has too many entries".into()));
            }
            prefs.home_layout = home_layout;
        }
        if let Some(hidden_hubs) = patch.hidden_hubs {
            if hidden_hubs.len() > 64 {
                return Err(Error::Validation("hiddenHubs has too many entries".into()));
            }
            prefs.hidden_hubs = hidden_hubs;
        }
        if let Some(order) = patch.nav_order {
            prefs.nav_order = clean_nav_paths(order, "navOrder")?;
        }
        if let Some(servers) = patch.saved_servers {
            prefs.saved_servers = clean_saved_servers(servers)?;
        }
        if let Some(personality) = patch.companion_personality {
            prefs.companion_personality = crate::assistant::clean_personality(&personality)?;
        }
        if let Some(hidden) = patch.hidden_nav {
            prefs.hidden_nav = clean_nav_paths(hidden, "hiddenNav")?;
        }
        if let Some(page) = patch.start_page {
            // Apps go here by themselves, so it must stay a path on this server.
            if page.trim_start().starts_with("//") || page.contains('\\') {
                return Err(Error::Validation("startPage has an invalid entry".into()));
            }
            prefs.start_page = clean_nav_paths(vec![page], "startPage")?.remove(0);
        }
        if let Some(changes) = patch.library_sort {
            self.sort_libraries(actor, &mut prefs.library_sort, changes).await?;
        }
        if let Some(hidden) = patch.hidden_search_sources {
            prefs.hidden_search_sources = clean_source_ids(hidden)?;
        }
        self.users.set_preferences(actor.user_id, &prefs).await?;
        Ok(prefs)
    }

    /// Merges `changes` into the user's sorting, without libraries that are gone or that the
    /// user cannot see, and without the default, which needs no entry.
    async fn sort_libraries(
        &self,
        actor: &Actor,
        sorts: &mut BTreeMap<String, LibrarySort>,
        changes: BTreeMap<String, LibrarySort>,
    ) -> Result<()> {
        if changes.keys().any(|id| id.parse::<i64>().is_err()) {
            return Err(Error::Validation("librarySort has an invalid library id".into()));
        }
        sorts.extend(changes);
        let visible: HashSet<String> = LibrariesRepo::new(self.db.clone())
            .list()
            .await?
            .into_iter()
            .filter(|library| actor.can_access_library(library.id))
            .map(|library| library.id.0.to_string())
            .collect();
        let default = LibrarySort { field: SortField::Title, order: SortOrder::Asc };
        sorts.retain(|id, sort| visible.contains(id) && *sort != default);
        Ok(())
    }

    pub async fn update_home_layout(
        &self,
        actor: &Actor,
        req: HomeLayoutRequest,
    ) -> Result<UserPreferences> {
        self.update_preferences(
            actor,
            UpdateUserPreferences {
                home_layout: Some(req.home_layout),
                hidden_hubs: req.hidden_hubs,
                ..Default::default()
            },
        )
        .await
    }

    /// Admins can read anyone; users only themselves (others are reported as not found).
    pub async fn get(&self, actor: &Actor, id: UserId) -> Result<User> {
        if !actor.is_admin && actor.user_id != id {
            return Err(Error::NotFound);
        }
        self.users.get(id).await?.ok_or(Error::NotFound)
    }

    pub async fn create(&self, actor: &Actor, input: CreateUser) -> Result<User> {
        actor.require_admin()?;
        let username = validate::username(&input.username)?;
        validate::password(&input.password)?;
        let display_name = validate::display_name(input.display_name.as_deref(), &username)?;

        let password = input.password;
        let hash = blocking(move || mbl_auth::hash_password(&password)).await?;
        let id = self
            .users
            .insert(
                &NewUser {
                    username: &username,
                    display_name: &display_name,
                    password_hash: &hash,
                    is_admin: input.is_admin,
                },
                now_ms(),
            )
            .await?;

        if input.is_managed || input.content_rating_ceiling.is_some() || input.library_ids.is_some()
        {
            access::update_user_permissions(
                &self.db,
                id,
                Some(input.is_managed),
                Some(input.content_rating_ceiling),
                input.library_ids,
            )
            .await?;
        }

        tracing::info!(user_id = %id, by = %actor.user_id, "user created");
        self.users.get(id).await?.ok_or(Error::NotFound)
    }

    /// Fetch security, managed user status, content rating ceiling, and library ACLs.
    pub async fn get_security_info(&self, actor: &Actor, id: UserId) -> Result<UserSecurityInfo> {
        if !actor.is_admin && actor.user_id != id {
            return Err(Error::NotFound);
        }
        access::get_user_security_info(&self.db, id).await?.ok_or(Error::NotFound)
    }

    /// Update managed status, content rating ceiling, or library ACLs (admin only).
    pub async fn update_permissions(
        &self,
        actor: &Actor,
        id: UserId,
        req: UpdateUserPermissionsRequest,
    ) -> Result<UserSecurityInfo> {
        actor.require_admin()?;
        self.users.get(id).await?.ok_or(Error::NotFound)?;

        access::update_user_permissions(
            &self.db,
            id,
            req.is_managed,
            req.content_rating_ceiling,
            req.library_ids,
        )
        .await?;

        self.get_security_info(actor, id).await
    }

    /// Set or clear a numeric PIN for a user profile (admin or self).
    pub async fn set_pin(&self, actor: &Actor, id: UserId, pin: Option<String>) -> Result<()> {
        if !actor.is_admin && actor.user_id != id {
            return Err(Error::NotFound);
        }
        let pin_hash = match pin {
            Some(ref p) if !p.trim().is_empty() => {
                let p = p.clone();
                Some(blocking(move || mbl_auth::hash_pin(&p)).await?)
            }
            _ => None,
        };

        access::set_user_pin(&self.db, id, pin_hash.as_deref()).await?;
        tracing::info!(user_id = %id, by = %actor.user_id, has_pin = pin_hash.is_some(), "user PIN updated");
        Ok(())
    }

    /// Verify a candidate numeric PIN against the user's stored PIN hash.
    pub async fn verify_pin(&self, _actor: &Actor, id: UserId, pin: &str) -> Result<bool> {
        let hash = access::get_user_pin_hash(&self.db, id).await?;
        let Some(stored_hash) = hash else {
            return Ok(true); // No PIN set
        };
        let pin = pin.to_string();
        blocking(move || Ok(mbl_auth::verify_pin(&pin, &stored_hash))).await
    }

    /// Users may change their own display name and password; only admins may change roles.
    pub async fn update(&self, actor: &Actor, id: UserId, patch: UpdateUser) -> Result<User> {
        let target = self.get(actor, id).await?;

        if let Some(is_admin) = patch.is_admin {
            actor.require_admin()?;
            if target.is_admin && !is_admin && self.users.count_admins().await? <= 1 {
                return Err(Error::Conflict("cannot demote the last admin".into()));
            }
        }
        let display_name = patch
            .display_name
            .as_deref()
            .map(|d| validate::display_name(Some(d), &target.username))
            .transpose()?;
        if let Some(p) = &patch.password {
            LdapService::new(self.db.clone()).check_password_is_here(id).await?;
            validate::password(p)?;
        }

        if let Some(name) = display_name {
            self.users.update_display_name(id, &name).await?;
        }
        if let Some(password) = patch.password {
            let hash = if actor.user_id == id {
                // Changing one's own password needs the current one.
                let current = patch.current_password.unwrap_or_default();
                let (_, stored) = self
                    .users
                    .get_credentials(&target.username)
                    .await?
                    .ok_or(Error::Unauthorized)?;
                let ok = blocking(move || Ok(mbl_auth::verify_password(&current, &stored))).await?;
                if !ok {
                    return Err(Error::Validation("The current password is not right".into()));
                }
                blocking(move || mbl_auth::hash_password(&password)).await?
            } else {
                actor.require_admin()?;
                blocking(move || mbl_auth::hash_password(&password)).await?
            };
            // Every session of the account ends.
            mbl_db::repo::password_resets::set_password(&self.db, id, &hash, false).await?;
        }
        if let Some(is_admin) = patch.is_admin {
            self.users.update_admin(id, is_admin).await?;
        }
        self.users.get(id).await?.ok_or(Error::NotFound)
    }

    pub async fn delete(&self, actor: &Actor, id: UserId) -> Result<()> {
        actor.require_admin()?;
        if actor.user_id == id {
            return Err(Error::Conflict("you cannot delete your own account".into()));
        }
        let target = self.users.get(id).await?.ok_or(Error::NotFound)?;
        if target.is_admin && self.users.count_admins().await? <= 1 {
            return Err(Error::Conflict("cannot delete the last admin".into()));
        }
        self.sessions.delete_all_for_user(id).await?;
        self.users.delete(id).await?;
        tracing::info!(user_id = %id, by = %actor.user_id, "user deleted");
        Ok(())
    }

    /// Permanently delete the caller's own account after password confirmation.
    ///
    /// Managed profiles are controlled by the household admin and cannot delete
    /// themselves; the last admin must hand over administration first.
    pub async fn delete_self(&self, actor: &Actor, password: &str) -> Result<()> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        let user = self.users.get(actor.user_id).await?.ok_or(Error::NotFound)?;
        if !LdapService::new(self.db.clone()).own_password_ok(user.id, password).await? {
            return Err(Error::Unauthorized);
        }
        if user.is_admin && self.users.count_admins().await? <= 1 {
            return Err(Error::Conflict(
                "the last admin cannot delete their own account; promote another admin first"
                    .into(),
            ));
        }
        self.sessions.delete_all_for_user(actor.user_id).await?;
        self.users.delete(actor.user_id).await?;
        tracing::info!(user_id = %actor.user_id, "user deleted own account");
        Ok(())
    }
}

fn validate_subtitle_style(sub: &SubtitleStylePreferences) -> Result<()> {
    if !VALID_SUB_SIZES.contains(&sub.size.as_str()) {
        return Err(Error::Validation(format!("invalid subtitle size: {}", sub.size)));
    }
    if !VALID_SUB_BACKGROUNDS.contains(&sub.background.as_str()) {
        return Err(Error::Validation(format!("invalid subtitle background: {}", sub.background)));
    }
    if !VALID_SUB_COLORS.contains(&sub.color.as_str()) {
        return Err(Error::Validation(format!("invalid subtitle color: {}", sub.color)));
    }
    if !VALID_SUB_FONTS.contains(&sub.font.as_str()) {
        return Err(Error::Validation(format!("invalid subtitle font: {}", sub.font)));
    }
    Ok(())
}

/// Menu entry paths as the web sends them: unique, starting with `/`, at most 64.
/// At most 16 servers, each a name (1–60 characters) and an `http(s)://host[:port]` address
/// without a path, credentials or query; the same address only once.
fn clean_saved_servers(
    servers: Vec<mbl_db::repo::users::SavedServer>,
) -> Result<Vec<mbl_db::repo::users::SavedServer>> {
    if servers.len() > 16 {
        return Err(Error::Validation("At most 16 saved servers".into()));
    }
    let mut out: Vec<mbl_db::repo::users::SavedServer> = Vec::new();
    for server in servers {
        let name = server.name.trim().to_owned();
        if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
            return Err(Error::Validation(
                "Give each server a name of at most 60 characters".into(),
            ));
        }
        let invalid = || {
            Error::Validation(format!(
                "{} is not a server address like http://192.168.1.20:8420",
                server.url.trim()
            ))
        };
        let parsed = reqwest::Url::parse(server.url.trim()).map_err(|_| invalid())?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || parsed.path() != "/"
        {
            return Err(invalid());
        }
        let url = parsed.origin().ascii_serialization();
        if !out.iter().any(|s| s.url == url) {
            out.push(mbl_db::repo::users::SavedServer { name, url });
        }
    }
    Ok(out)
}

/// Ids this version does not know are kept: a newer app or a later version may.
fn clean_source_ids(ids: Vec<String>) -> Result<Vec<String>> {
    let known_form =
        |id: &String| (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric());
    if ids.len() > 32 || !ids.iter().all(known_form) {
        return Err(Error::Validation("hiddenSearchSources has an invalid entry".into()));
    }
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

fn clean_nav_paths(paths: Vec<String>, field: &str) -> Result<Vec<String>> {
    if paths.len() > 64 {
        return Err(Error::Validation(format!("{field} has too many entries")));
    }
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        let path = path.trim().to_owned();
        if !path.starts_with('/') || path.len() > 100 || path.contains(char::is_whitespace) {
            return Err(Error::Validation(format!("{field} has an invalid entry")));
        }
        if !out.contains(&path) {
            out.push(path);
        }
    }
    Ok(out)
}
