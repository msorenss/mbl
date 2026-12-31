//! Names of subtitle files beside a video (`Movie.en.srt`, `Movie.eng.sdh.srt`).

/// Recognized external subtitle file extensions and their normalized codec names.
pub const SUBTITLE_EXTS: &[(&str, &str)] =
    &[("srt", "srt"), ("ass", "ass"), ("ssa", "ass"), ("vtt", "vtt"), ("sub", "subrip")];

/// Parsed metadata from a sidecar subtitle filename suffix (e.g. `.en.forced.srt` or `.eng.sdh.srt`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SidecarMeta {
    pub codec: String,
    pub language: Option<String>,
    pub forced: bool,
    pub default: bool,
    pub sdh: bool,
    /// MBL generated it from the speech (`.whisper.`).
    pub generated: bool,
}

/// Parse `candidate_filename` against `media_stem`.
///
/// Examples for `media_stem = "Movie"`:
/// - `Movie.en.srt` -> `language: Some("en"), forced: false, sdh: false, codec: "srt"`
/// - `Movie.en.forced.srt` -> `language: Some("en"), forced: true, sdh: false, codec: "srt"`
/// - `Movie.eng.sdh.srt` -> `language: Some("eng"), forced: false, sdh: true, codec: "srt"`
pub fn parse_sidecar_filename(media_stem: &str, candidate_filename: &str) -> Option<SidecarMeta> {
    let (cand_stem, ext) = candidate_filename.rsplit_once('.')?;
    let codec = SUBTITLE_EXTS
        .iter()
        .find(|(e, _)| e.eq_ignore_ascii_case(ext))
        .map(|(_, c)| (*c).to_owned())?;

    if cand_stem.len() < media_stem.len() {
        return None;
    }
    let (prefix, rest) = cand_stem.split_at(media_stem.len());
    if !prefix.eq_ignore_ascii_case(media_stem) {
        return None;
    }

    if rest.is_empty() {
        return Some(SidecarMeta { codec, ..Default::default() });
    }
    let suffix = rest.strip_prefix('.')?;

    let mut meta = SidecarMeta { codec, ..Default::default() };
    for raw_token in suffix.split('.').filter(|t| !t.is_empty()) {
        let lower = raw_token.to_ascii_lowercase();
        match lower.as_str() {
            "forced" | "force" => meta.forced = true,
            "default" => meta.default = true,
            "sdh" | "cc" | "hi" => meta.sdh = true,
            // Written by MBL's subtitle generation (`Movie.en.whisper.srt`).
            "whisper" => meta.generated = true,
            _ if is_language_token(&lower) && meta.language.is_none() => {
                meta.language = Some(lower);
            }
            _ => {}
        }
    }

    Some(meta)
}

fn is_language_token(tok: &str) -> bool {
    if (2..=3).contains(&tok.len()) && tok.chars().all(|c| c.is_ascii_alphabetic()) {
        return true;
    }
    if let Some((lang, region)) = tok.split_once('-') {
        return (2..=3).contains(&lang.len())
            && lang.chars().all(|c| c.is_ascii_alphabetic())
            && (2..=4).contains(&region.len())
            && region.chars().all(|c| c.is_ascii_alphanumeric());
    }
    false
}
