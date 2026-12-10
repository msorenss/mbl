//! Other episode orders for a series (absolute, DVD, any TMDB episode group): which aired
//! episode a local (season, episode) number means.

use std::collections::HashMap;

use crate::tmdb::{TmdbEpisodeGroup, TmdbGroupSeason, TmdbSeasonSummary};

/// How a series' files are numbered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EpisodeOrder {
    /// As first aired (TMDB's own seasons); the default.
    Aired,
    /// One running number (`Show - 125.mkv`), kept in season 1.
    Absolute,
    /// As on the DVDs.
    Dvd,
    /// A TMDB episode group by id.
    Group(String),
}

impl EpisodeOrder {
    /// `aired`, `absolute`, `dvd` or a TMDB episode group id (letters and digits).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        Some(match s {
            "" | "aired" => Self::Aired,
            "absolute" => Self::Absolute,
            "dvd" => Self::Dvd,
            id if id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                Self::Group(id.to_owned())
            }
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Aired => "aired",
            Self::Absolute => "absolute",
            Self::Dvd => "dvd",
            Self::Group(id) => id,
        }
    }

    /// The TMDB group to use, when the order is one: absolute and DVD take TMDB's first group
    /// of that type (2 absolute, 3 DVD).
    pub fn group_id<'a>(&'a self, groups: &'a [TmdbEpisodeGroup]) -> Option<&'a str> {
        let of_kind = |k: u8| groups.iter().find(|g| g.kind == k).map(|g| g.id.as_str());
        match self {
            Self::Aired => None,
            Self::Absolute => of_kind(2),
            Self::Dvd => of_kind(3),
            Self::Group(id) => Some(id.as_str()),
        }
    }
}

/// Local (season, episode) → aired (season, episode) for an episode group. A group with one
/// season is numbered as season 1; otherwise seasons named "Specials" are season 0 and the
/// others count 1, 2, … in the group's order. Episodes count from 1.
pub fn group_map(seasons: &[TmdbGroupSeason]) -> HashMap<(u32, u32), (u32, u32)> {
    let mut map = HashMap::new();
    let single = seasons.len() == 1;
    let mut next = 1u32;
    for season in seasons {
        let local = if single {
            1
        } else if season.name.to_ascii_lowercase().contains("special") {
            0
        } else {
            next += 1;
            next - 1
        };
        for (i, aired) in season.episodes.iter().enumerate() {
            let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
            map.entry((local, n)).or_insert(*aired);
        }
    }
    map
}

/// Local (1, n) → aired (season, episode) by counting aired episodes of seasons 1, 2, … in
/// order (absolute numbering without a TMDB group).
pub fn absolute_map(seasons: &[TmdbSeasonSummary]) -> HashMap<(u32, u32), (u32, u32)> {
    let mut sorted: Vec<&TmdbSeasonSummary> = seasons.iter().filter(|s| s.number > 0).collect();
    sorted.sort_by_key(|s| s.number);
    let mut map = HashMap::new();
    let mut n = 0u32;
    for s in sorted {
        for e in 1..=s.episode_count {
            n += 1;
            map.insert((1, n), (s.number, e));
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn season(name: &str, order: i64, eps: &[(u32, u32)]) -> TmdbGroupSeason {
        TmdbGroupSeason { name: name.into(), order, episodes: eps.to_vec() }
    }

    #[test]
    fn orders_parse_and_pick_their_group() {
        assert_eq!(EpisodeOrder::parse(""), Some(EpisodeOrder::Aired));
        assert_eq!(EpisodeOrder::parse("dvd"), Some(EpisodeOrder::Dvd));
        assert_eq!(
            EpisodeOrder::parse("5eb730dfca7ec6001f7beb51").unwrap().as_str(),
            "5eb730dfca7ec6001f7beb51"
        );
        assert_eq!(EpisodeOrder::parse("../x"), None);
        let groups = vec![
            TmdbEpisodeGroup {
                id: "a".into(),
                name: "Absolute".into(),
                kind: 2,
                episode_count: 3,
                group_count: 1,
            },
            TmdbEpisodeGroup {
                id: "d".into(),
                name: "DVD".into(),
                kind: 3,
                episode_count: 3,
                group_count: 2,
            },
        ];
        assert_eq!(EpisodeOrder::Dvd.group_id(&groups), Some("d"));
        assert_eq!(EpisodeOrder::Absolute.group_id(&groups), Some("a"));
        assert_eq!(EpisodeOrder::Aired.group_id(&groups), None);
    }

    #[test]
    fn groups_and_absolute_numbers_map_to_aired_episodes() {
        // DVD order: the aired pilot (1x02) comes first on the DVD.
        let dvd = group_map(&[
            season("Specials", 0, &[(0, 1)]),
            season("DVD 1", 1, &[(1, 2), (1, 1)]),
            season("DVD 2", 2, &[(1, 3)]),
        ]);
        assert_eq!(dvd[&(1, 1)], (1, 2));
        assert_eq!(dvd[&(1, 2)], (1, 1));
        assert_eq!(dvd[&(2, 1)], (1, 3));
        assert_eq!(dvd[&(0, 1)], (0, 1));
        let absolute = group_map(&[season("Absolute", 1, &[(1, 1), (1, 2), (2, 1)])]);
        assert_eq!(absolute[&(1, 3)], (2, 1));

        let counted = absolute_map(&[
            TmdbSeasonSummary { number: 0, episode_count: 4, name: None },
            TmdbSeasonSummary { number: 2, episode_count: 2, name: None },
            TmdbSeasonSummary { number: 1, episode_count: 3, name: None },
        ]);
        assert_eq!(counted[&(1, 3)], (1, 3));
        assert_eq!(counted[&(1, 4)], (2, 1));
        assert_eq!(counted.len(), 5);
    }
}
