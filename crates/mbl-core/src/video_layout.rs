//! Stereo 3D and spherical (180°/360°) layout of a video, for headsets (MBL Quest) that must
//! split the picture per eye or wrap it around the viewer.
//!
//! The layout comes from the file's own metadata when it has any (ffprobe's `Stereo 3D` and
//! `Spherical Mapping` side data, read by `mbl-probe`), otherwise from tags in the file name
//! (`.3D.HSBS.`, `.OU.`, `_180_LR`, …). Whether a side-by-side or over-under picture is "half"
//! (each eye squeezed to half the picture) or "full" is never in the metadata; it follows from
//! the picture's display shape unless the file name says so.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How the two eyes' pictures are packed into one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StereoMode {
    /// One picture for both eyes (ordinary video).
    Mono,
    /// Left eye in the left half, right eye in the right half, each at its full width.
    Sbs,
    /// Side by side, each eye squeezed to half the width (stretch it back when showing).
    HalfSbs,
    /// Left eye on top, right eye below, each at its full height.
    Ou,
    /// Over-under, each eye squeezed to half the height.
    HalfOu,
}

impl StereoMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mono => "mono",
            Self::Sbs => "sbs",
            Self::HalfSbs => "half_sbs",
            Self::Ou => "ou",
            Self::HalfOu => "half_ou",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "mono" => Self::Mono,
            "sbs" => Self::Sbs,
            "half_sbs" => Self::HalfSbs,
            "ou" => Self::Ou,
            "half_ou" => Self::HalfOu,
            _ => return None,
        })
    }
}

/// How the picture is mapped around the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    /// An ordinary flat picture.
    Flat,
    /// Equirectangular over the front half (VR180).
    #[serde(rename = "equirect_180")]
    Equirect180,
    /// Equirectangular all the way round.
    #[serde(rename = "equirect_360")]
    Equirect360,
}

impl Projection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Equirect180 => "equirect_180",
            Self::Equirect360 => "equirect_360",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "flat" => Self::Flat,
            "equirect_180" => Self::Equirect180,
            "equirect_360" => Self::Equirect360,
            _ => return None,
        })
    }
}

/// Stereo packing as file metadata states it (without half or full).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Packing {
    SideBySide,
    TopBottom,
}

/// What a file name says about the layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NameHint {
    pub packing: Option<Packing>,
    /// `Some(true)` for half (`HSBS`, `Half-OU`), `Some(false)` for full (`FSBS`), else unknown.
    pub half: Option<bool>,
    pub projection: Option<Projection>,
}

/// Read layout tags from a file path's name (the folders are not looked at).
///
/// Tags are whole words between `.`, `_`, `-`, spaces and brackets, in any case. Short or
/// number-like tags (`OU`, `TAB`, `TB`, `LR`, `180`, `360`) do not count as the first word, so
/// a film called "360" is not taken for a 360° video.
pub fn name_hint(path: &str) -> NameHint {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = match file.rsplit_once('.') {
        Some((stem, ext)) if (1..=5).contains(&ext.len()) => stem,
        _ => file,
    };
    let words: Vec<String> = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut hint = NameHint::default();
    for (i, word) in words.iter().enumerate() {
        let previous = i.checked_sub(1).map(|p| words[p].as_str());
        let size = match previous {
            Some("half" | "h") => Some(true),
            Some("full" | "f") => Some(false),
            _ => None,
        };
        let later = i > 0;
        match word.as_str() {
            "hsbs" | "halfsbs" => set(&mut hint, Packing::SideBySide, Some(true)),
            "fsbs" | "fullsbs" => set(&mut hint, Packing::SideBySide, Some(false)),
            "sbs" => set(&mut hint, Packing::SideBySide, size),
            "hou" | "htab" | "halfou" | "halftab" => set(&mut hint, Packing::TopBottom, Some(true)),
            "fou" | "ftab" | "fullou" | "fulltab" => {
                set(&mut hint, Packing::TopBottom, Some(false))
            }
            "ou" | "tab" | "tb" if later => set(&mut hint, Packing::TopBottom, size),
            "lr" if later => set(&mut hint, Packing::SideBySide, size),
            "vr180" | "180vr" => hint.projection = Some(Projection::Equirect180),
            "vr360" | "360vr" => hint.projection = Some(Projection::Equirect360),
            "180" if later => hint.projection = Some(Projection::Equirect180),
            "360" if later => hint.projection = Some(Projection::Equirect360),
            _ => {}
        }
    }
    hint
}

fn set(hint: &mut NameHint, packing: Packing, half: Option<bool>) {
    if hint.packing.is_none() {
        hint.packing = Some(packing);
        hint.half = half;
    }
}

/// The layout to report for a video: its metadata first, then the file name.
///
/// `display_aspect` is the picture's shown width over height (coded width × sample aspect ratio
/// over height), used to tell half from full when nothing says which.
pub fn resolve(
    meta_packing: Option<Packing>,
    meta_projection: Option<Projection>,
    path: &str,
    display_aspect: Option<f64>,
) -> (StereoMode, Projection) {
    let hint = name_hint(path);
    let projection = meta_projection
        .filter(|p| *p != Projection::Flat)
        .or(hint.projection)
        .unwrap_or(Projection::Flat);
    let (packing, half) = match meta_packing {
        // A name that agrees can still say half or full.
        Some(packing) => (Some(packing), hint.half.filter(|_| hint.packing == Some(packing))),
        None => (hint.packing, hint.half),
    };
    let Some(packing) = packing else {
        return (StereoMode::Mono, projection);
    };
    let half = half.unwrap_or_else(|| looks_half(packing, projection, display_aspect));
    let mode = match (packing, half) {
        (Packing::SideBySide, false) => StereoMode::Sbs,
        (Packing::SideBySide, true) => StereoMode::HalfSbs,
        (Packing::TopBottom, false) => StereoMode::Ou,
        (Packing::TopBottom, true) => StereoMode::HalfOu,
    };
    (mode, projection)
}

/// Whether a packed picture of this shape squeezes each eye. Each eye of a full picture keeps
/// its own shape: about 16:9–2.4:1 for a flat film, 1:1 for 180°, 2:1 for 360°.
fn looks_half(packing: Packing, projection: Projection, aspect: Option<f64>) -> bool {
    let Some(aspect) = aspect.filter(|a| a.is_finite() && *a > 0.0) else {
        return true;
    };
    match (packing, projection) {
        // Full: two 16:9…2.4:1 pictures side by side (3.56…4.8). Half: 1.78…2.4.
        (Packing::SideBySide, Projection::Flat) => aspect < 2.5,
        // Full: 0.89…1.2. Half: 1.33 (4:3)…2.4.
        (Packing::TopBottom, Projection::Flat) => aspect >= 1.25,
        (Packing::SideBySide, Projection::Equirect180) => aspect < 1.5,
        (Packing::SideBySide, Projection::Equirect360) => aspect < 3.0,
        (Packing::TopBottom, Projection::Equirect180) => aspect >= 0.75,
        (Packing::TopBottom, Projection::Equirect360) => aspect >= 1.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_tags() {
        let h = name_hint("/films/Avatar (2009)/Avatar.2009.3D.HSBS.1080p.mkv");
        assert_eq!((h.packing, h.half), (Some(Packing::SideBySide), Some(true)));
        let h = name_hint("Gravity 2013 3D Half-OU.mkv");
        assert_eq!((h.packing, h.half), (Some(Packing::TopBottom), Some(true)));
        let h = name_hint("Gravity.2013.3D.Full-SBS.mkv");
        assert_eq!((h.packing, h.half), (Some(Packing::SideBySide), Some(false)));
        let h = name_hint("Hugo.2011.3D.SBS.mkv");
        assert_eq!((h.packing, h.half), (Some(Packing::SideBySide), None));
        let h = name_hint("Alps_trip_180_LR.mp4");
        assert_eq!(
            (h.packing, h.projection),
            (Some(Packing::SideBySide), Some(Projection::Equirect180))
        );
        let h = name_hint("C:\\Video\\Dive 360 TB.mp4");
        assert_eq!(
            (h.packing, h.projection),
            (Some(Packing::TopBottom), Some(Projection::Equirect360))
        );
        assert_eq!(name_hint("concert_vr360.mp4").projection, Some(Projection::Equirect360));
        // Ordinary names and look-alikes.
        assert_eq!(name_hint("/films/360 (2011)/360.2011.1080p.mkv"), NameHint::default());
        assert_eq!(name_hint("Tab.Hunter.Confidential.2015.mkv"), NameHint::default());
        assert_eq!(name_hint("Show.S01E02.360p.mkv"), NameHint::default());
        assert_eq!(name_hint("Subsonic.mkv"), NameHint::default());
    }

    #[test]
    fn half_or_full_follows_the_name_then_the_shape() {
        let flat = |path: &str, meta, aspect| resolve(meta, None, path, Some(aspect)).0;
        assert_eq!(flat("a.3D.HSBS.mkv", None, 3.56), StereoMode::HalfSbs);
        assert_eq!(flat("a.3D.SBS.mkv", None, 3.56), StereoMode::Sbs);
        assert_eq!(flat("a.3D.SBS.mkv", None, 1.78), StereoMode::HalfSbs);
        assert_eq!(flat("a.mkv", Some(Packing::SideBySide), 2.4), StereoMode::HalfSbs);
        assert_eq!(flat("a.mkv", Some(Packing::TopBottom), 0.89), StereoMode::Ou);
        assert_eq!(flat("a.mkv", Some(Packing::TopBottom), 1.78), StereoMode::HalfOu);
        assert_eq!(flat("a.mkv", None, 1.78), StereoMode::Mono);
        // Metadata wins over a name that disagrees, and the name's size only counts when it agrees.
        assert_eq!(flat("a.HOU.mkv", Some(Packing::SideBySide), 3.56), StereoMode::Sbs);
        assert_eq!(flat("a.HSBS.mkv", Some(Packing::SideBySide), 3.56), StereoMode::HalfSbs);
        // Spherical pictures: each eye is 1:1 at 180°, 2:1 at 360°.
        assert_eq!(
            resolve(None, Some(Projection::Equirect180), "a_LR.mp4", Some(2.0)),
            (StereoMode::Sbs, Projection::Equirect180)
        );
        assert_eq!(
            resolve(Some(Packing::TopBottom), Some(Projection::Equirect360), "a.mp4", Some(1.0)),
            (StereoMode::Ou, Projection::Equirect360)
        );
        assert_eq!(
            resolve(None, None, "dive_360.mp4", Some(2.0)),
            (StereoMode::Mono, Projection::Equirect360)
        );
        assert_eq!(resolve(None, None, "a.SBS.mkv", None).0, StereoMode::HalfSbs);
    }

    #[test]
    fn names_round_trip() {
        for m in [
            StereoMode::Mono,
            StereoMode::Sbs,
            StereoMode::HalfSbs,
            StereoMode::Ou,
            StereoMode::HalfOu,
        ] {
            assert_eq!(StereoMode::parse(m.as_str()), Some(m));
            assert_eq!(serde_json::to_value(m).unwrap(), m.as_str());
        }
        for p in [Projection::Flat, Projection::Equirect180, Projection::Equirect360] {
            assert_eq!(Projection::parse(p.as_str()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), p.as_str());
        }
    }
}
