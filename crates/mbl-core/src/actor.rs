use serde::{Deserialize, Serialize};

use crate::{LibraryId, UserId};

/// The identity on whose behalf a service call runs. Every service method takes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub user_id: UserId,
    pub is_admin: bool,
    pub library_access: LibraryAccess,
    #[serde(default)]
    pub is_managed: bool,
    #[serde(default)]
    pub content_rating_ceiling: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibraryAccess {
    All,
    Only(Vec<LibraryId>),
}

impl Actor {
    pub fn admin(user_id: UserId) -> Self {
        Self {
            user_id,
            is_admin: true,
            library_access: LibraryAccess::All,
            is_managed: false,
            content_rating_ceiling: None,
        }
    }

    pub fn user(user_id: UserId) -> Self {
        Self {
            user_id,
            is_admin: false,
            library_access: LibraryAccess::All,
            is_managed: false,
            content_rating_ceiling: None,
        }
    }

    pub fn require_admin(&self) -> crate::Result<()> {
        if self.is_admin { Ok(()) } else { Err(crate::Error::Forbidden) }
    }

    pub fn can_access_library(&self, id: LibraryId) -> bool {
        if self.is_admin {
            return true;
        }
        match &self.library_access {
            LibraryAccess::All => true,
            LibraryAccess::Only(ids) => ids.contains(&id),
        }
    }

    pub fn can_view_rating(&self, item_rating: Option<&str>) -> bool {
        if self.is_admin {
            return true;
        }
        let Some(ceiling) = &self.content_rating_ceiling else {
            return true;
        };
        allows_content_rating(ceiling, item_rating)
    }
}

/// Known age ratings after [`normalize_rating_key`], with their strictness level:
/// 0 = all ages, 1 = PG, 2 = PG-13/12, 3 = R/15–18, 4 = adults only or unrated.
/// US film and TV ratings come first; Swedish, German (FSK), British and other
/// common national labels follow. Unknown non-empty labels count as level 2.
pub const RATING_LEVELS: &[(&str, u8)] = &[
    // United States (MPA and TV Parental Guidelines)
    ("G", 0),
    ("TVY", 0),
    ("TVG", 0),
    ("PG", 1),
    ("TVY7", 1),
    ("TVY7FV", 1),
    ("TVPG", 1),
    ("PG13", 2),
    ("TV14", 2),
    ("R", 3),
    ("TVMA", 3),
    ("NC17", 4),
    ("X", 4),
    ("NR", 4),
    ("UNRATED", 4),
    ("AO", 4),
    // Generic and game-style labels
    ("U", 0),
    ("ALL", 0),
    ("EC", 0),
    ("E", 1),
    ("T", 2),
    ("M", 3),
    // Numeric ages (Sweden, Germany, Nordics, ...)
    ("0", 0),
    ("BTL", 0),
    ("6", 1),
    ("7", 1),
    ("11", 2),
    ("12", 2),
    ("14", 2),
    ("15", 3),
    ("16", 3),
    ("18", 3),
    // Germany (FSK)
    ("FSK0", 0),
    ("FSK6", 1),
    ("FSK12", 2),
    ("FSK16", 3),
    ("FSK18", 3),
    // United Kingdom (BBFC)
    ("12A", 2),
    ("R18", 4),
];

/// Setting with the ISO 3166-1 country whose age ratings metadata agents prefer.
pub const CERTIFICATION_COUNTRY_KEY: &str = "metadata_certification_country";

/// Settings key for the metadata language (TMDB, `en-US` by default).
pub const METADATA_LANGUAGE_KEY: &str = "metadata_language";

/// A TMDB language tag (`sv-SE`, `en-US`, `pt-BR`), normalised to `xx-YY`, or `None`.
pub fn valid_language(raw: &str) -> Option<String> {
    let (lang, region) = raw.trim().split_once(['-', '_'])?;
    (lang.len() == 2
        && region.len() == 2
        && lang.chars().all(|c| c.is_ascii_alphabetic())
        && region.chars().all(|c| c.is_ascii_alphabetic()))
    .then(|| format!("{}-{}", lang.to_ascii_lowercase(), region.to_ascii_uppercase()))
}

/// A two-letter country code in upper case, or `None`.
pub fn valid_country(raw: &str) -> Option<String> {
    let c = raw.trim();
    (c.len() == 2 && c.chars().all(|ch| ch.is_ascii_alphabetic())).then(|| c.to_ascii_uppercase())
}

/// Uppercase without `-`, `_` and spaces: `PG-13` → `PG13`, `TV-MA` → `TVMA`.
pub fn normalize_rating_key(rating: &str) -> String {
    rating.trim().to_ascii_uppercase().replace(['-', '_', ' '], "")
}

/// Numerical strictness level for common motion picture and TV parental content ratings.
pub fn content_rating_level(rating: &str) -> u8 {
    let clean = normalize_rating_key(rating);
    RATING_LEVELS.iter().find(|(key, _)| *key == clean).map_or(2, |(_, level)| *level)
}

/// Known normalized labels whose level passes `keep`, for SQL filters that must
/// agree with [`content_rating_level`].
pub fn rating_keys_where(mut keep: impl FnMut(u8) -> bool) -> Vec<&'static str> {
    RATING_LEVELS.iter().filter(|(_, level)| keep(*level)).map(|(key, _)| *key).collect()
}

/// A display label from TMDB, an NFO or an editor: trims `Rated ` and a country
/// prefix (`US:R` → `R`) and keeps the rest as written. Empty input gives `None`.
pub fn clean_content_rating(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if let Some((country, rest)) = s.split_once(':')
        && country.trim().len() == 2
        && country.trim().chars().all(|c| c.is_ascii_alphabetic())
    {
        s = rest.trim();
    }
    if s.len() > 6 && s[..6].eq_ignore_ascii_case("rated ") {
        s = s[6..].trim();
    }
    (!s.is_empty() && s.len() <= 32).then(|| s.to_owned())
}

/// Check if `item_rating` is allowed under `ceiling`.
pub fn allows_content_rating(ceiling: &str, item_rating: Option<&str>) -> bool {
    let max_lvl = content_rating_level(ceiling);
    match item_rating {
        Some(r) if !r.trim().is_empty() => content_rating_level(r) <= max_lvl,
        // Items without an explicit rating inherit the default allow policy if ceiling >= PG (lvl 1)
        _ => max_lvl >= 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_and_library_checks() {
        let user = Actor {
            user_id: UserId(2),
            is_admin: false,
            library_access: LibraryAccess::Only(vec![LibraryId(1)]),
            is_managed: false,
            content_rating_ceiling: None,
        };
        assert!(user.require_admin().is_err());
        assert!(user.can_access_library(LibraryId(1)));
        assert!(!user.can_access_library(LibraryId(2)));

        let admin = Actor::admin(UserId(1));
        assert!(admin.require_admin().is_ok());
        assert!(admin.can_access_library(LibraryId(99)));
    }

    #[test]
    fn content_rating_ceilings_m6_1() {
        let kid = Actor {
            user_id: UserId(3),
            is_admin: false,
            library_access: LibraryAccess::All,
            is_managed: true,
            content_rating_ceiling: Some("PG".into()),
        };
        assert!(kid.can_view_rating(Some("G")));
        assert!(kid.can_view_rating(Some("TV-Y7")));
        assert!(kid.can_view_rating(Some("PG")));
        assert!(!kid.can_view_rating(Some("PG-13")));
        assert!(!kid.can_view_rating(Some("R")));
        assert!(!kid.can_view_rating(Some("TV-MA")));

        let teen = Actor {
            user_id: UserId(4),
            is_admin: false,
            library_access: LibraryAccess::All,
            is_managed: true,
            content_rating_ceiling: Some("PG-13".into()),
        };
        assert!(teen.can_view_rating(Some("PG")));
        assert!(teen.can_view_rating(Some("PG-13")));
        assert!(teen.can_view_rating(Some("TV-14")));
        assert!(!teen.can_view_rating(Some("R")));
        assert!(!teen.can_view_rating(Some("TV-MA")));
    }

    #[test]
    fn national_ratings_have_levels() {
        assert_eq!(content_rating_level("Btl"), 0);
        assert_eq!(content_rating_level("7"), 1);
        assert_eq!(content_rating_level("11"), 2);
        assert_eq!(content_rating_level("15"), 3);
        assert_eq!(content_rating_level("FSK 12"), 2);
        assert_eq!(content_rating_level("12A"), 2);
        assert_eq!(content_rating_level("0"), 0);
        assert_eq!(content_rating_level("something odd"), 2);
        let kid = Actor {
            user_id: UserId(3),
            is_admin: false,
            library_access: LibraryAccess::All,
            is_managed: true,
            content_rating_ceiling: Some("PG".into()),
        };
        assert!(kid.can_view_rating(Some("Btl")));
        assert!(!kid.can_view_rating(Some("15")));
    }

    #[test]
    fn cleans_rating_labels() {
        assert_eq!(clean_content_rating("Rated R").as_deref(), Some("R"));
        assert_eq!(clean_content_rating("US:PG-13").as_deref(), Some("PG-13"));
        assert_eq!(clean_content_rating(" se : 15 ").as_deref(), Some("15"));
        assert_eq!(clean_content_rating("TV-MA").as_deref(), Some("TV-MA"));
        assert_eq!(clean_content_rating("  "), None);
    }
}
