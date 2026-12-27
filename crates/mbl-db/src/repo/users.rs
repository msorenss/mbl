use std::collections::BTreeMap;

use mbl_core::{Result, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::items::{SortField, SortOrder};
use crate::{Db, map_unique};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleStylePreferences {
    /// `"sm" | "md" | "lg" | "xl"`, default `"md"`.
    pub size: String,
    /// `"none" | "dim" | "solid"`, default `"dim"`.
    pub background: String,
    /// `"white" | "yellow" | "cyan"`, default `"white"`.
    pub color: String,
    /// `"sans" | "serif" | "mono"`, default `"sans"`.
    #[serde(default = "default_subtitle_font")]
    pub font: String,
    /// Move subtitles to where people speak in the audio, for files timed for another cut or
    /// frame rate. Default off.
    #[serde(default)]
    pub match_speech: bool,
}

fn default_subtitle_font() -> String {
    "sans".to_owned()
}

impl Default for SubtitleStylePreferences {
    fn default() -> Self {
        Self {
            size: "md".to_owned(),
            background: "dim".to_owned(),
            color: "white".to_owned(),
            font: default_subtitle_font(),
            match_speech: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct UserPreferences {
    /// `"dark" | "oled" | "light" | "high-contrast"`, default `"dark"`.
    pub theme: String,
    /// `"amber" | "indigo" | "emerald" | "rose" | "cyan" | "violet"`, default `"amber"`.
    pub accent: String,
    /// `"en" | "sv" | "de"`, default `"en"`.
    pub locale: String,
    pub reduced_motion: bool,
    pub night_mode: bool,
    pub audio_offset_ms: i64,
    pub subtitle_style: SubtitleStylePreferences,
    /// Ordered hub keys (`"continueWatching"`, `"upNext"`, `"recentlyAdded.<id>"`).
    pub home_layout: Vec<String>,
    /// Hub keys hidden by the user on the Home screen.
    pub hidden_hubs: Vec<String>,
    /// Menu entries (their paths) in the user's order; entries missing here keep their
    /// default place after the ordered ones. The menu everyone has: `/`, `/libraries`,
    /// `/search`, `/karaoke`, `/livetv` and `/webtv`; and under Personal `/collections`,
    /// `/discover`, `/matchmaker`, `/together`, `/requests`, `/remote`, `/stats` and
    /// `/account`. Administrators also have `/admin` and paths below it. Keep entries you do
    /// not know when you save: other apps and later versions may.
    pub nav_order: Vec<String>,
    /// Menu entries the user has hidden.
    pub hidden_nav: Vec<String>,
    /// The menu entry (its path, as in `navOrder`) the app opens on; `/` is Home. An app that
    /// has no such page, or not for this user, opens Home. It applies when the app is opened
    /// and when another person takes over; Home in the menu is always Home.
    pub start_page: String,
    /// How the user sorts each library, by library id; a library missing here is sorted by
    /// title from A.
    #[serde(deserialize_with = "known_sorts")]
    pub library_sort: BTreeMap<String, LibrarySort>,
    /// Places the general search leaves out for this user, by their id in
    /// `/api/v1/search/sources`; everything else that is available is searched. Keep ids you do
    /// not know when you save: other apps and later versions may.
    pub hidden_search_sources: Vec<String>,
    /// Other MBL servers (or other addresses of this one) the user switches to from Settings.
    pub saved_servers: Vec<SavedServer>,
    /// How the built-in watch companion should talk to this user ("talk like a cowboy in
    /// Italian"); empty for the server's default. MBL's own rules always come first.
    pub companion_personality: String,
}

/// How a library is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LibrarySort {
    pub field: SortField,
    pub order: SortOrder,
}

/// Leaves out what this version does not know, so that one new way to sort does not lose the
/// user's other preferences after going back to an older MBL.
fn known_sorts<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, LibrarySort>, D::Error> {
    let raw = BTreeMap::<String, serde_json::Value>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|(id, sort)| Some((id, serde_json::from_value(sort).ok()?)))
        .collect())
}

/// A server address the user saved for quick switching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SavedServer {
    pub name: String,
    /// The server's web address, e.g. `http://192.168.1.20:8420`.
    pub url: String,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            theme: "dark".to_owned(),
            accent: "amber".to_owned(),
            locale: "en".to_owned(),
            reduced_motion: false,
            night_mode: false,
            audio_offset_ms: 0,
            subtitle_style: SubtitleStylePreferences::default(),
            home_layout: Vec::new(),
            hidden_hubs: Vec::new(),
            nav_order: Vec::new(),
            hidden_nav: Vec::new(),
            start_page: "/".to_owned(),
            library_sort: BTreeMap::new(),
            hidden_search_sources: Vec::new(),
            saved_servers: Vec::new(),
            companion_personality: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUserPreferences {
    pub theme: Option<String>,
    pub accent: Option<String>,
    pub locale: Option<String>,
    pub reduced_motion: Option<bool>,
    pub night_mode: Option<bool>,
    pub audio_offset_ms: Option<i64>,
    pub subtitle_style: Option<SubtitleStylePreferences>,
    pub home_layout: Option<Vec<String>>,
    pub hidden_hubs: Option<Vec<String>>,
    pub nav_order: Option<Vec<String>>,
    pub hidden_nav: Option<Vec<String>>,
    pub start_page: Option<String>,
    /// Only the libraries to change; the others keep their sorting. `title` and `asc` is the
    /// default and is then left out of the answer, as are libraries the user cannot see.
    pub library_sort: Option<BTreeMap<String, LibrarySort>>,
    pub hidden_search_sources: Option<Vec<String>>,
    pub saved_servers: Option<Vec<SavedServer>>,
    /// At most 500 characters; empty uses the server's default.
    pub companion_personality: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HomeLayoutRequest {
    pub home_layout: Vec<String>,
    #[serde(default)]
    pub hidden_hubs: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct User {
    pub id: UserId,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewUser<'a> {
    pub username: &'a str,
    pub display_name: &'a str,
    pub password_hash: &'a str,
    pub is_admin: bool,
}

#[derive(Debug, Clone)]
pub struct UsersRepo {
    db: Db,
}

impl UsersRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn count(&self) -> Result<i64> {
        Ok(sqlx::query_scalar!("SELECT COUNT(*) FROM users").fetch_one(&self.db.read).await?)
    }

    pub async fn count_admins(&self) -> Result<i64> {
        Ok(sqlx::query_scalar!("SELECT COUNT(*) FROM users WHERE is_admin = 1")
            .fetch_one(&self.db.read)
            .await?)
    }

    /// Atomically insert the first (admin) user. Returns `None` if any user already exists.
    pub async fn insert_first_admin(&self, u: &NewUser<'_>, now: i64) -> Result<Option<UserId>> {
        let id = sqlx::query_scalar!(
            r#"INSERT INTO users (username, display_name, password_hash, is_admin, created_at)
               SELECT ?, ?, ?, 1, ? WHERE NOT EXISTS (SELECT 1 FROM users)
               RETURNING id AS "id!: UserId""#,
            u.username,
            u.display_name,
            u.password_hash,
            now
        )
        .fetch_optional(&self.db.write)
        .await
        .map_err(|e| map_unique(e, "username already exists"))?;
        Ok(id)
    }

    pub async fn insert(&self, u: &NewUser<'_>, now: i64) -> Result<UserId> {
        let id = sqlx::query_scalar!(
            r#"INSERT INTO users (username, display_name, password_hash, is_admin, created_at)
               VALUES (?, ?, ?, ?, ?)
               RETURNING id AS "id!: UserId""#,
            u.username,
            u.display_name,
            u.password_hash,
            u.is_admin,
            now
        )
        .fetch_one(&self.db.write)
        .await
        .map_err(|e| map_unique(e, "username already exists"))?;
        Ok(id)
    }

    pub async fn get(&self, id: UserId) -> Result<Option<User>> {
        Ok(sqlx::query_as!(
            User,
            r#"SELECT id AS "id: UserId", username, display_name,
                      is_admin AS "is_admin: bool", created_at
               FROM users WHERE id = ?"#,
            id
        )
        .fetch_optional(&self.db.read)
        .await?)
    }

    /// User plus password hash, for login.
    pub async fn get_credentials(&self, username: &str) -> Result<Option<(User, String)>> {
        let row = sqlx::query!(
            r#"SELECT id AS "id: UserId", username, display_name,
                      is_admin AS "is_admin: bool", created_at, password_hash
               FROM users WHERE username = ?"#,
            username
        )
        .fetch_optional(&self.db.read)
        .await?;
        Ok(row.map(|r| {
            let user = User {
                id: r.id,
                username: r.username,
                display_name: r.display_name,
                is_admin: r.is_admin,
                created_at: r.created_at,
            };
            (user, r.password_hash)
        }))
    }

    pub async fn list(&self) -> Result<Vec<User>> {
        Ok(sqlx::query_as!(
            User,
            r#"SELECT id AS "id: UserId", username, display_name,
                      is_admin AS "is_admin: bool", created_at
               FROM users ORDER BY username COLLATE NOCASE"#
        )
        .fetch_all(&self.db.read)
        .await?)
    }

    pub async fn get_preferences(&self, id: UserId) -> Result<Option<UserPreferences>> {
        let raw: Option<String> = sqlx::query_scalar("SELECT preferences FROM users WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.db.read)
            .await?;
        Ok(raw.map(|s| serde_json::from_str::<UserPreferences>(&s).unwrap_or_default()))
    }

    pub async fn set_preferences(&self, id: UserId, prefs: &UserPreferences) -> Result<bool> {
        let json = serde_json::to_string(prefs).map_err(mbl_core::Error::internal)?;
        let res = sqlx::query("UPDATE users SET preferences = ? WHERE id = ?")
            .bind(json)
            .bind(id)
            .execute(&self.db.write)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn update_display_name(&self, id: UserId, display_name: &str) -> Result<bool> {
        let res = sqlx::query!("UPDATE users SET display_name = ? WHERE id = ?", display_name, id)
            .execute(&self.db.write)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn update_password(&self, id: UserId, password_hash: &str) -> Result<bool> {
        let res =
            sqlx::query!("UPDATE users SET password_hash = ? WHERE id = ?", password_hash, id)
                .execute(&self.db.write)
                .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn update_admin(&self, id: UserId, is_admin: bool) -> Result<bool> {
        let res = sqlx::query!("UPDATE users SET is_admin = ? WHERE id = ?", is_admin, id)
            .execute(&self.db.write)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn delete(&self, id: UserId) -> Result<bool> {
        let res =
            sqlx::query!("DELETE FROM users WHERE id = ?", id).execute(&self.db.write).await?;
        Ok(res.rows_affected() > 0)
    }
}
