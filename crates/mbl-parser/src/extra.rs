use std::sync::LazyLock;

use regex::Regex;

use crate::common::{components, re, stem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtraKind {
    Trailer,
    Featurette,
    BehindTheScenes,
    DeletedScene,
    Interview,
    Scene,
    Short,
    Other,
}

static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)[-_ .](trailer|featurette|behindthescenes|deleted|deletedscene|interview|scene|short|other|extra)$",
    )
});
static SAMPLE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)(?:^|[ ._\-\[(])sample(?:[ ._\-\])]|$)"));

fn kind_from_word(word: &str) -> Option<ExtraKind> {
    Some(match word.to_ascii_lowercase().as_str() {
        "trailer" | "trailers" => ExtraKind::Trailer,
        "featurette" | "featurettes" => ExtraKind::Featurette,
        "behindthescenes" | "behind the scenes" => ExtraKind::BehindTheScenes,
        "deleted" | "deletedscene" | "deleted scenes" => ExtraKind::DeletedScene,
        "interview" | "interviews" => ExtraKind::Interview,
        "scene" | "scenes" => ExtraKind::Scene,
        "short" | "shorts" => ExtraKind::Short,
        "other" | "others" | "extra" | "extras" => ExtraKind::Other,
        _ => return None,
    })
}

/// Classify Plex-style extras: `Movie-trailer.mkv` or files inside `Trailers/`, `Featurettes/`, ...
pub fn classify_extra(path: &str) -> Option<ExtraKind> {
    let comps = components(path);
    let (file, dirs) = comps.split_last()?;
    let name = stem(file);
    if let Some(c) = SUFFIX.captures(name) {
        return kind_from_word(&c[1]);
    }
    if name.eq_ignore_ascii_case("trailer") {
        return Some(ExtraKind::Trailer);
    }
    dirs.last().and_then(|d| kind_from_word(d))
}

impl ExtraKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trailer => "trailer",
            Self::Featurette => "featurette",
            Self::BehindTheScenes => "behindthescenes",
            Self::DeletedScene => "deletedscene",
            Self::Interview => "interview",
            Self::Scene => "scene",
            Self::Short => "short",
            Self::Other => "other",
        }
    }
}

/// Where an extra's movie is: the folder it shares with the movie and, for `Movie-trailer.mkv`,
/// the movie's file name without extension (`Movie`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraOwner {
    pub kind: ExtraKind,
    /// Folders to go up from the extra's own folder (1 for `Trailers/x.mkv`).
    pub up: usize,
    pub movie_stem: Option<String>,
}

/// Like [`classify_extra`], with where to look for the movie the extra belongs to.
pub fn extra_owner(path: &str) -> Option<ExtraOwner> {
    let comps = components(path);
    let (file, dirs) = comps.split_last()?;
    let name = stem(file);
    if let Some(c) = SUFFIX.captures(name) {
        let kind = kind_from_word(&c[1])?;
        let base = name[..c.get(0)?.start()].trim();
        let movie_stem = (!base.is_empty()).then(|| base.to_owned());
        return Some(ExtraOwner { kind, up: 0, movie_stem });
    }
    if name.eq_ignore_ascii_case("trailer") {
        return Some(ExtraOwner { kind: ExtraKind::Trailer, up: 0, movie_stem: None });
    }
    let kind = dirs.last().and_then(|d| kind_from_word(d))?;
    Some(ExtraOwner { kind, up: 1, movie_stem: None })
}

/// Release samples (`movie-sample.mkv`, `Sample/…`) that should never be imported.
pub fn is_sample(path: &str) -> bool {
    let comps = components(path);
    let Some((file, dirs)) = comps.split_last() else {
        return false;
    };
    SAMPLE.is_match(stem(file)) || dirs.last().is_some_and(|d| d.eq_ignore_ascii_case("sample"))
}

#[cfg(test)]
mod owner_tests {
    use super::*;

    #[test]
    fn extras_know_where_their_movie_is() {
        assert_eq!(
            extra_owner("Heat (1995)/Heat (1995)-trailer.mkv"),
            Some(ExtraOwner {
                kind: ExtraKind::Trailer,
                up: 0,
                movie_stem: Some("Heat (1995)".into())
            })
        );
        assert_eq!(
            extra_owner("Heat (1995)/trailer.mp4"),
            Some(ExtraOwner { kind: ExtraKind::Trailer, up: 0, movie_stem: None })
        );
        assert_eq!(
            extra_owner("Heat (1995)/Trailers/Teaser.mp4"),
            Some(ExtraOwner { kind: ExtraKind::Trailer, up: 1, movie_stem: None })
        );
        assert_eq!(extra_owner("Heat (1995)/Heat (1995).mkv"), None);
        assert_eq!(ExtraKind::Featurette.as_str(), "featurette");
    }
}
