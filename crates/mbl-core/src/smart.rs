//! Rules for smart lists (collections, playlists and virtual channels). The query that
//! evaluates them lives in `mbl_db::repo::smart`.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{Error, LibraryId, MediaKind, Result};

/// Default number of titles in a smart list.
pub const DEFAULT_LIMIT: u32 = 100;
/// Most titles a smart list holds.
pub const MAX_LIMIT: u32 = 500;

/// Whether the viewer has seen a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WatchedRule {
    Unwatched,
    Watched,
    InProgress,
}

/// The order of a smart list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SmartSort {
    /// Newest in the library first.
    #[default]
    AddedDesc,
    Title,
    /// Newest release year first.
    YearDesc,
    /// Oldest release year first.
    YearAsc,
    /// Highest community rating first.
    RatingDesc,
    /// Library order: show, season and episode number, then title (for channels and playlists
    /// of episodes).
    Episode,
}

/// Rules for a smart list. Every rule that is set must hold; lists in a rule mean "any of".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SmartRules {
    /// Only these libraries (empty: every library the viewer may see).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub library_ids: Vec<LibraryId>,
    /// Kinds of titles (empty: films and shows).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<MediaKind>,
    /// At least one of these genres.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    /// None of these genres.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude_genres: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year_from: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year_to: Option<i64>,
    /// Community rating (0–10) at least this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_rating: Option<f64>,
    /// The viewer's own rating (1–10) at least this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_my_rating: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watched: Option<WatchedRule>,
    /// Added to the library within this many days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_within_days: Option<u32>,
    /// The title contains this text (case ignored).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_contains: Option<String>,
    /// One of these age ratings (`PG-13`, `15`…).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub content_ratings: Vec<String>,
    pub sort: SmartSort,
    /// How many titles at most ([`DEFAULT_LIMIT`] when left out, at most [`MAX_LIMIT`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

fn clean_list(list: &mut Vec<String>, what: &str) -> Result<()> {
    for value in list.iter_mut() {
        *value = value.trim().to_owned();
        if value.chars().count() > 100 {
            return Err(Error::Validation(format!("A {what} is too long")));
        }
    }
    list.retain(|v| !v.is_empty());
    list.dedup();
    if list.len() > 30 {
        return Err(Error::Validation(format!("Choose at most 30 {what}s")));
    }
    Ok(())
}

impl SmartRules {
    /// Parse stored or sent rules and check them.
    pub fn parse(json: &str) -> Result<Self> {
        let rules: Self = serde_json::from_str(json)
            .map_err(|e| Error::Validation(format!("The smart filter could not be read: {e}")))?;
        rules.validated()
    }

    /// The same rules, trimmed and checked.
    pub fn validated(mut self) -> Result<Self> {
        clean_list(&mut self.genres, "genre")?;
        clean_list(&mut self.exclude_genres, "genre")?;
        clean_list(&mut self.content_ratings, "age rating")?;
        if self.kinds.iter().any(|k| matches!(k, MediaKind::Collection | MediaKind::Extra)) {
            return Err(Error::Validation("Smart lists hold films, shows, music or photos".into()));
        }
        self.kinds.dedup();
        self.library_ids.dedup();
        if self.library_ids.len() > 50 {
            return Err(Error::Validation("Choose at most 50 libraries".into()));
        }
        for year in [self.year_from, self.year_to].into_iter().flatten() {
            if !(1800..=3000).contains(&year) {
                return Err(Error::Validation("Years must be between 1800 and 3000".into()));
            }
        }
        if let (Some(from), Some(to)) = (self.year_from, self.year_to)
            && from > to
        {
            return Err(Error::Validation("The first year comes after the last".into()));
        }
        if let Some(r) = self.min_rating
            && !(0.0..=10.0).contains(&r)
        {
            return Err(Error::Validation("The rating must be between 0 and 10".into()));
        }
        if let Some(r) = self.min_my_rating
            && !(1..=10).contains(&r)
        {
            return Err(Error::Validation("Your rating must be between 1 and 10".into()));
        }
        if let Some(days) = self.added_within_days
            && !(1..=36_500).contains(&days)
        {
            return Err(Error::Validation("Choose between 1 and 36500 days".into()));
        }
        if let Some(text) = &mut self.title_contains {
            *text = text.trim().to_owned();
            if text.chars().count() > 100 {
                return Err(Error::Validation("The title text is too long".into()));
            }
        }
        if self.title_contains.as_deref() == Some("") {
            self.title_contains = None;
        }
        if let Some(limit) = self.limit
            && !(1..=MAX_LIMIT).contains(&limit)
        {
            return Err(Error::Validation(format!("A smart list holds 1 to {MAX_LIMIT} titles")));
        }
        Ok(self)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_read_trimmed_and_checked() {
        let rules = SmartRules::parse(
            r#"{"genres":[" Drama ","","Drama"],"yearFrom":1990,"yearTo":1999,"watched":"unwatched","sort":"rating_desc"}"#,
        )
        .unwrap();
        assert_eq!(rules.genres, vec!["Drama"]);
        assert_eq!(rules.watched, Some(WatchedRule::Unwatched));
        assert_eq!(rules.sort, SmartSort::RatingDesc);
        assert_eq!(rules.limit(), DEFAULT_LIMIT);
        assert!(SmartRules::parse("{}").is_ok());
        assert!(SmartRules::parse(r#"{"yearFrom":2000,"yearTo":1990}"#).is_err());
        assert!(SmartRules::parse(r#"{"minRating":11}"#).is_err());
        assert!(SmartRules::parse(r#"{"limit":0}"#).is_err());
        assert!(SmartRules::parse(r#"{"kinds":["extra"]}"#).is_err());
        assert!(SmartRules::parse("not json").is_err());
        let back = SmartRules::parse(&rules.to_json()).unwrap();
        assert_eq!(back, rules);
    }
}
