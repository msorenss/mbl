//! Plugin protocol, ABI 1: manifest, capabilities and the JSON messages exchanged with WASM
//! and external plugins.
//!
//! Everything here is wire format. Field names are camelCase and stable within one ABI
//! version: fields may be added (plugins and hosts ignore unknown fields), but none are
//! removed or retyped. Breaking changes need a new [`PLUGIN_ABI`]. The JSON schema in
//! `docs/plugins/plugin-api.json` is generated from these types with
//! `cargo xtask plugin-schema --write`.

use serde::{Deserialize, Serialize};
use utoipa::{OpenApi, ToSchema};

use crate::{Error, Result};

/// The plugin ABI this server speaks. A manifest must declare exactly this value.
pub const PLUGIN_ABI: u32 = 1;

/// Largest manifest file MBL reads, in bytes.
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// How a plugin runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// A `.wasm` module run inside MBL with Extism, with no direct file or network access.
    Wasm,
    /// A separate service the admin runs; MBL calls it over HTTP(S) with a token.
    External,
}

/// An extension point a plugin implements. Serialized as its dotted name.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
pub enum Capability {
    #[serde(rename = "metadata.movie")]
    MetadataMovie,
    #[serde(rename = "metadata.series")]
    MetadataSeries,
    #[serde(rename = "metadata.episode")]
    MetadataEpisode,
    #[serde(rename = "metadata.person")]
    MetadataPerson,
    #[serde(rename = "metadata.ratings")]
    MetadataRatings,
    #[serde(rename = "metadata.images")]
    MetadataImages,
    #[serde(rename = "subtitles")]
    Subtitles,
    #[serde(rename = "lyrics")]
    Lyrics,
    #[serde(rename = "web.search")]
    WebSearch,
    #[serde(rename = "online.search")]
    OnlineSearch,
    #[serde(rename = "online.resolve")]
    OnlineResolve,
    #[serde(rename = "channel.feed")]
    ChannelFeed,
    #[serde(rename = "notify")]
    Notify,
    #[serde(rename = "task")]
    Task,
}

impl Capability {
    pub const ALL: [Capability; 14] = [
        Self::MetadataMovie,
        Self::MetadataSeries,
        Self::MetadataEpisode,
        Self::MetadataPerson,
        Self::MetadataRatings,
        Self::MetadataImages,
        Self::Subtitles,
        Self::Lyrics,
        Self::WebSearch,
        Self::OnlineSearch,
        Self::OnlineResolve,
        Self::ChannelFeed,
        Self::Notify,
        Self::Task,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MetadataMovie => "metadata.movie",
            Self::MetadataSeries => "metadata.series",
            Self::MetadataEpisode => "metadata.episode",
            Self::MetadataPerson => "metadata.person",
            Self::MetadataRatings => "metadata.ratings",
            Self::MetadataImages => "metadata.images",
            Self::Subtitles => "subtitles",
            Self::Lyrics => "lyrics",
            Self::WebSearch => "web.search",
            Self::OnlineSearch => "online.search",
            Self::OnlineResolve => "online.resolve",
            Self::ChannelFeed => "channel.feed",
            Self::Notify => "notify",
            Self::Task => "task",
        }
    }

    /// Whether MBL asks plugins for this today. The others are part of the ABI but nothing
    /// calls them yet; the admin view says so before a plugin is approved. Turn one on here
    /// together with the code that calls it.
    pub fn in_use(self) -> bool {
        matches!(
            self,
            Self::MetadataRatings
                | Self::Subtitles
                | Self::Lyrics
                | Self::WebSearch
                | Self::OnlineSearch
                | Self::OnlineResolve
                | Self::Notify
                | Self::Task
        )
    }

    /// The calls MBL makes for this capability. A plugin answers all of them, except
    /// `online.resolve` → `search`, which is optional: one without it says `unsupported`.
    pub fn calls(self) -> &'static [&'static str] {
        match self {
            Self::MetadataMovie
            | Self::MetadataSeries
            | Self::MetadataEpisode
            | Self::MetadataPerson => &["search", "get"],
            Self::MetadataRatings => &["ratings"],
            Self::MetadataImages => &["images"],
            Self::Subtitles => &["search", "download"],
            Self::Lyrics => &["get"],
            Self::WebSearch | Self::OnlineSearch => &["search"],
            Self::OnlineResolve => &["resolve", "search"],
            Self::ChannelFeed => &["feeds", "items"],
            Self::Notify => &["event"],
            Self::Task => &["run"],
        }
    }
}

/// `mbl-plugin.toml`, the file at the root of every plugin package. Keys are snake_case, as
/// usual in TOML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginManifestV1 {
    /// Reverse-domain id, for example `se.example.viki`. Lowercase, unique, never reused.
    pub id: String,
    pub name: String,
    /// SemVer `MAJOR.MINOR.PATCH`, optionally with a `-pre` suffix.
    pub version: String,
    /// Must equal [`PLUGIN_ABI`].
    pub abi: u32,
    /// Oldest MBL version the plugin works with (`MAJOR.MINOR.PATCH`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_mbl: Option<String>,
    pub kind: PluginKind,
    /// The `.wasm` file inside the package. Not used by external plugins, whose address
    /// the admin configures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    pub capabilities: Vec<Capability>,
    /// The only hosts a WASM plugin may call through `http_request`. `*.example.com` covers
    /// subdomains but not `example.com` itself. External plugins list none.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// Sites whose page addresses this plugin's `online.resolve` turns into streams, even when
    /// another provider found the page (for example `www.youtube.com` for an extractor). Same
    /// patterns as `hosts`. Needs the `online.resolve` capability.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extracts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// SPDX licence expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// JSON Schema (an `object` schema) for the plugin's settings. The admin view builds its
    /// form from it. Properties with `"secret": true` are write-only through the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Object)]
    pub settings: Option<serde_json::Value>,
}

impl PluginManifestV1 {
    /// Parse and validate `mbl-plugin.toml`.
    pub fn from_toml(text: &str) -> Result<Self> {
        if text.len() > MAX_MANIFEST_BYTES {
            return Err(Error::Validation("plugin manifest is larger than 64 KiB".into()));
        }
        let manifest: Self = toml::from_str(text)
            .map_err(|e| Error::Validation(format!("invalid plugin manifest: {e}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Check every rule a host relies on. The error names the first broken field.
    pub fn validate(&self) -> Result<()> {
        let bad = |field: &str, why: &str| Err(Error::Validation(format!("{field}: {why}")));
        if !valid_id(&self.id) {
            return bad("id", "use a lowercase reverse-domain id such as se.example.viki");
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return bad("name", "1–80 printable characters");
        }
        if parse_version(&self.version).is_none() {
            return bad("version", "use SemVer MAJOR.MINOR.PATCH");
        }
        if self.abi != PLUGIN_ABI {
            return bad("abi", &format!("this MBL speaks plugin ABI {PLUGIN_ABI}"));
        }
        if let Some(min) = &self.min_mbl
            && parse_version(min).is_none()
        {
            return bad("min_mbl", "use MAJOR.MINOR.PATCH");
        }
        if self.capabilities.is_empty() {
            return bad("capabilities", "declare at least one capability");
        }
        let mut seen = self.capabilities.clone();
        seen.sort();
        seen.dedup();
        if seen.len() != self.capabilities.len() {
            return bad("capabilities", "duplicate capability");
        }
        match self.kind {
            PluginKind::Wasm => match self.entry.as_deref() {
                Some(entry) if valid_entry(entry) => {}
                _ => return bad("entry", "a relative path to a .wasm file inside the package"),
            },
            PluginKind::External => {
                if self.entry.is_some() {
                    return bad("entry", "external plugins have no entry; the admin sets the URL");
                }
                if !self.hosts.is_empty() {
                    return bad("hosts", "external plugins make their own requests");
                }
            }
        }
        if self.hosts.len() > 32 {
            return bad("hosts", "at most 32 hosts");
        }
        if let Some(host) = self.hosts.iter().find(|h| !valid_host_pattern(h)) {
            return bad("hosts", &format!("'{host}' is not a DNS name or *.name"));
        }
        if self.extracts.len() > 32 {
            return bad("extracts", "at most 32 sites");
        }
        if let Some(host) = self.extracts.iter().find(|h| !valid_host_pattern(h)) {
            return bad("extracts", &format!("'{host}' is not a DNS name or *.name"));
        }
        if !self.extracts.is_empty() && !self.capabilities.contains(&Capability::OnlineResolve) {
            return bad("extracts", "needs the online.resolve capability");
        }
        if let Some(settings) = &self.settings
            && settings.get("type").and_then(serde_json::Value::as_str) != Some("object")
        {
            return bad("settings", "must be a JSON Schema with \"type\": \"object\"");
        }
        Ok(())
    }

    /// Whether a WASM plugin may call `host` (already lowercased, without port).
    pub fn allows_host(&self, host: &str) -> bool {
        host_allowed(&self.hosts, host)
    }

    /// Whether this plugin's `online.resolve` turns pages on `host` into streams.
    pub fn extracts_host(&self, host: &str) -> bool {
        host_allowed(&self.extracts, host)
    }

    /// Whether this plugin can run on MBL `version` (`MAJOR.MINOR.PATCH`).
    pub fn supports_mbl(&self, version: &str) -> bool {
        match (self.min_mbl.as_deref().and_then(parse_version), parse_version(version)) {
            (Some(min), Some(current)) => current >= min,
            (None, _) => true,
            (Some(_), None) => false,
        }
    }
}

/// Whether `host` (lowercase, no port) matches one of the manifest's `hosts` patterns.
pub fn host_allowed(patterns: &[String], host: &str) -> bool {
    let host = host.trim_end_matches('.');
    patterns.iter().any(|pattern| match pattern.strip_prefix("*.") {
        Some(base) => host.len() > base.len() + 1 && host.ends_with(&format!(".{base}")),
        None => pattern == host,
    })
}

fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    id.len() <= 100
        && parts.len() >= 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                && !p.starts_with('-')
                && !p.ends_with('-')
        })
        && parts[0].starts_with(|c: char| c.is_ascii_lowercase())
}

fn valid_entry(entry: &str) -> bool {
    entry.ends_with(".wasm")
        && entry.len() <= 200
        && !entry.starts_with('/')
        && !entry.contains('\\')
        && !entry.contains(':')
        && entry.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

fn valid_host_pattern(pattern: &str) -> bool {
    let host = pattern.strip_prefix("*.").unwrap_or(pattern);
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
        // A dotted-quad is an address, not a name.
        && !labels.iter().all(|l| l.chars().all(|c| c.is_ascii_digit()))
}

/// `MAJOR.MINOR.PATCH` with an optional `-pre`/`+build` suffix, compared without the suffix.
pub fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let core = version.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let number = |p: Option<&str>| -> Option<u64> {
        let p = p?;
        if p.is_empty() || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        p.parse().ok()
    };
    let v = (number(parts.next())?, number(parts.next())?, number(parts.next())?);
    parts.next().is_none().then_some(v)
}

// ---------------------------------------------------------------------------
// Envelope
// ---------------------------------------------------------------------------

/// What MBL sends for every call. WASM plugins get it as the input of the exported function
/// `mbl_call`; external plugins as the body of `POST {base}/v1/call`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PluginRequest {
    pub abi: u32,
    pub capability: Capability,
    /// One of [`Capability::calls`].
    pub call: String,
    /// Opaque id for logs; the same value appears in MBL's diagnostic log.
    pub request_id: String,
    /// The plugin's current settings, secrets included.
    #[schema(value_type = Object)]
    pub settings: serde_json::Value,
    /// The call's input, one of the `*Input` schemas.
    #[schema(value_type = Object)]
    pub input: serde_json::Value,
}

/// What a plugin answers: exactly one of `ok` or `error`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PluginResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub ok: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PluginError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PluginError {
    pub code: PluginErrorCode,
    /// Shown to the admin; never to viewers.
    pub message: String,
    /// For `rate_limited`/`unavailable`: how long MBL should wait before calling again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    /// `online.resolve`: why the site does not play this video, for a message the viewer can
    /// use: `signIn`, `ageLimit`, `cookiesRejected`, `busy`, `private`, `membersOnly`,
    /// `region`, `notStarted` or `removed`. Others are ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginErrorCode {
    /// Nothing matched. Not counted as a failure.
    NotFound,
    /// The input was not acceptable.
    InvalidInput,
    /// A setting (often a key) is missing or rejected.
    NotConfigured,
    RateLimited,
    /// The remote service is down or timed out.
    Unavailable,
    /// The call is not implemented.
    Unsupported,
    Internal,
}

// ---------------------------------------------------------------------------
// Shared values
// ---------------------------------------------------------------------------

/// Known ids of a title. Hosts fill in what they have; plugins use what they understand.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExternalIds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub musicbrainz: Option<String>,
    /// Ids in other namespaces, e.g. `{"mdl": "12345"}`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub other: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TitleKind {
    Movie,
    Series,
    Season,
    Episode,
    Person,
}

/// The title MBL asks about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleRef {
    pub kind: TitleKind,
    #[serde(default)]
    pub ids: ExternalIds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    /// For seasons/episodes: the series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_ids: Option<ExternalIds>,
    /// BCP 47 language the viewer prefers, e.g. `sv-SE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

// ---------------------------------------------------------------------------
// metadata.*
// ---------------------------------------------------------------------------

/// `metadata.*` → `search`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSearchInput {
    pub query: TitleRef,
    /// At most this many results (1–50).
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSearchOutput {
    pub results: Vec<MetadataCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetadataCandidate {
    pub ids: ExternalIds,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    /// 0.0–1.0, the plugin's own confidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
}

/// `metadata.*` → `get`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetadataGetInput {
    pub title: TitleRef,
}

/// Fields a plugin knows. Absent fields leave MBL's value unchanged; locked fields are never
/// overwritten.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetadataGetOutput {
    #[serde(default)]
    pub ids: ExternalIds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tagline: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub studios: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub certifications: Vec<Certification>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Credit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Certification {
    /// ISO 3166-1 alpha-2.
    pub country: String,
    /// The rating as the country writes it, e.g. `15`, `TV-MA`.
    pub rating: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    pub name: String,
    /// `actor`, `director`, `writer`, `producer`, `creator`, …
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    #[serde(default)]
    pub ids: ExternalIds,
}

/// `metadata.ratings` → `ratings`. Looked up by id only, never by name.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RatingsInput {
    pub title: TitleRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RatingsOutput {
    pub ratings: Vec<Rating>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    /// `imdb`, `tmdb`, `trakt`, `letterboxd`, `rt_critics`, `rt_audience`, `metacritic`,
    /// `metacritic_user`, or `x-<plugin>-<name>` for others.
    pub source: String,
    pub value: f64,
    /// The scale's top, e.g. 10 or 100.
    pub max: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub votes: Option<u64>,
    /// The rating's page at the source, `https` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// `metadata.images` → `images`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImagesInput {
    pub title: TitleRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImagesOutput {
    pub images: Vec<RemoteImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageKind {
    Poster,
    Backdrop,
    Logo,
    Thumb,
    Banner,
    Profile,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemoteImage {
    pub kind: ImageKind,
    /// `https` only. MBL downloads it through its own fetcher.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

// ---------------------------------------------------------------------------
// subtitles
// ---------------------------------------------------------------------------

/// `subtitles` → `search`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearchInput {
    pub title: TitleRef,
    /// ISO 639-1 codes in the viewer's order of preference.
    pub languages: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearchOutput {
    pub results: Vec<SubtitleCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCandidate {
    /// The plugin's own id, passed back to `download`.
    pub id: String,
    pub language: String,
    pub name: String,
    #[serde(default)]
    pub hearing_impaired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<u64>,
}

/// `subtitles` → `download`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDownloadInput {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDownloadOutput {
    /// `srt`, `vtt` or `ass`.
    pub format: String,
    /// UTF-8 text, at most 2 MiB.
    pub text: String,
}

// ---------------------------------------------------------------------------
// lyrics
// ---------------------------------------------------------------------------

/// `lyrics` → `get`. MBL asks after its built-in sources, only when an admin has turned online
/// lyrics on, and remembers the answer for the song.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricsInput {
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// The recording's length; absent for a video, whose length seldom matches the record's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// Answer `not_found` when there are no lyrics.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricsOutput {
    /// LRC (`[mm:ss.xx]` per line, with `<mm:ss.xx>` per word when known) or plain text, at
    /// most 1 MiB. MBL sees by itself whether it is timed.
    pub text: String,
}

/// `web.search` → `search`: a search engine for the whole web, answered with
/// [`OnlineSearchOutput`]. WebTV asks one engine at a time, in its own order; an engine's
/// extra words and quotes in `query` are passed on as they are. For a plugin that only knows
/// its own site, use `online.search`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebSearchInput {
    pub query: String,
    pub limit: u32,
}

// ---------------------------------------------------------------------------
// online.*
// ---------------------------------------------------------------------------

/// `online.search` → `search`. Either a free-text query or a known title (with episode list
/// ids) is given; plugins answer with pages that may hold it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSearchInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<TitleRef>,
    /// Other titles to try, e.g. the Korean original.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternative_titles: Vec<String>,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSearchOutput {
    pub hits: Vec<OnlineHit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineHit {
    /// Public `http(s)` page. MBL checks it before fetching anything.
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The title the plugin believes this page is, when it knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matches: Option<TitleRef>,
    /// How long the video is, when the site's list says it (karaoke search, MBL 3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// `online.resolve` → `resolve`. The capability has an optional second call, `search`
/// ([`WebSearchInput`] → [`OnlineSearchOutput`]): videos on the plugin's own site for some
/// words. MBL's karaoke search asks the plugin that handles YouTube addresses for it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineResolveInput {
    pub url: String,
    /// The episode MBL is looking for, when it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted: Option<TitleRef>,
    /// Set by MBL 1.6.0 and later: it can combine a video-only stream with a separate audio
    /// stream (see [`StreamCandidate::audio_url`]). Older MBL leaves it out, and a plugin must
    /// then only offer streams that have both picture and sound.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub separate_audio: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineResolveOutput {
    /// What the page is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<TitleRef>,
    /// Episode pages listed on a series or season page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub episodes: Vec<OnlineEpisode>,
    /// Playable media for this page, best first. MBL verifies each before offering it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub streams: Vec<StreamCandidate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<OnlineSubtitle>,
    /// Set when the page needs sign-in, payment, DRM or a region; MBL then offers a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restriction: Option<String>,
    /// For a music video: the song, as the site describes it. MBL uses it to find lyrics and
    /// karaoke files (MBL 2.11 and later; older MBL ignores it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<OnlineMusic>,
    /// For a music video: parts that are not music (a scene, speech), which MBL's player skips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<SkipSegment>,
}

/// A part of a video, in milliseconds from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkipSegment {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// The song in a music video, as the site describes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineMusic {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// The video's length in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineEpisode {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StreamFormat {
    Hls,
    Mp4,
    Webm,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamCandidate {
    pub url: String,
    pub format: StreamFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// A separate audio stream for a video-only `url` (as YouTube serves 720p and higher).
    /// Both must be fragmented MP4 with a `sidx` index at the start, H.264 video and AAC audio;
    /// MBL fetches them piece by piece and combines them without re-encoding. Only send it
    /// when [`OnlineResolveInput::separate_audio`] is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_url: Option<String>,
    /// Extra request headers the media needs (e.g. `Referer`). Only `Referer`, `Origin` and
    /// `User-Agent` are honoured.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub headers: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSubtitle {
    pub url: String,
    pub language: String,
    /// `vtt` or `srt`.
    pub format: String,
}

// ---------------------------------------------------------------------------
// channel.feed, notify, task
// ---------------------------------------------------------------------------

/// `channel.feed` → `feeds` has empty input and answers [`FeedsOutput`].
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedsOutput {
    pub feeds: Vec<FeedInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedInfo {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// `channel.feed` → `items`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedItemsInput {
    pub feed: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedItemsOutput {
    pub items: Vec<FeedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    pub id: String,
    pub title: String,
    /// Page to resolve with `online.resolve`, or direct media.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// `notify` → `event`. The same event names and payloads as webhooks, and `test`. `playback.*`
/// events tell who watches what, so they are only sent to a plugin whose boolean setting
/// `playbackEvents` is on.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotifyInput {
    /// e.g. `playback.started`, `media.added`, `movienight.decided`.
    pub event: String,
    #[schema(value_type = Object)]
    pub payload: serde_json::Value,
}

/// `task` → `run`. Answers `{}` or an error. MBL runs it every `everyHours` hours, a number
/// setting of the plugin (1–720; 24 when there is none), and tries a failed run again after
/// an hour.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskInput {
    /// Milliseconds since the Unix epoch of the previous successful run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_ms: Option<i64>,
}

// ---------------------------------------------------------------------------
// Host functions (WASM)
// ---------------------------------------------------------------------------

/// Input of the host function `mbl_http_request`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostHttpRequest {
    /// `GET`, `HEAD` or `POST`.
    pub method: String,
    /// A public `https` URL whose host is in the manifest's `hosts`.
    pub url: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub headers: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostHttpResponse {
    pub status: u16,
    /// Lowercased names.
    pub headers: std::collections::BTreeMap<String, String>,
    /// Text body (lossy UTF-8), at most 4 MiB.
    pub body: String,
    /// The URL after redirects.
    pub url: String,
}

/// Input of the host functions `mbl_storage_get` (only `key`) and `mbl_storage_set`: small
/// texts a plugin keeps between calls, such as a session or what it has already fetched.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostStorageRequest {
    /// 1–200 bytes.
    pub key: String,
    /// For `mbl_storage_set`: at most 256 KiB; absent or null deletes the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// What `mbl_storage_get` answers in `ok`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostStorageValue {
    /// Null when nothing is saved under the key.
    pub value: Option<String>,
}

/// Input of the host function `mbl_log`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostLog {
    /// `debug`, `info`, `warn` or `error`.
    pub level: String,
    pub message: String,
}

/// Every schema of ABI 1, for `docs/plugins/plugin-api.json`.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "MBL plugin API",
        version = "1",
        description = "Plugin ABI 1 messages. Generated from mbl-core::plugin_api."
    ),
    components(schemas(
        PluginKind,
        Capability,
        PluginManifestV1,
        PluginRequest,
        PluginResponse,
        PluginError,
        PluginErrorCode,
        ExternalIds,
        TitleKind,
        TitleRef,
        MetadataSearchInput,
        MetadataSearchOutput,
        MetadataCandidate,
        MetadataGetInput,
        MetadataGetOutput,
        Certification,
        Credit,
        RatingsInput,
        RatingsOutput,
        Rating,
        ImagesInput,
        ImagesOutput,
        ImageKind,
        RemoteImage,
        SubtitleSearchInput,
        SubtitleSearchOutput,
        SubtitleCandidate,
        SubtitleDownloadInput,
        SubtitleDownloadOutput,
        LyricsInput,
        LyricsOutput,
        WebSearchInput,
        OnlineSearchInput,
        OnlineSearchOutput,
        OnlineHit,
        OnlineResolveInput,
        OnlineResolveOutput,
        OnlineEpisode,
        StreamFormat,
        StreamCandidate,
        OnlineSubtitle,
        FeedsOutput,
        FeedInfo,
        FeedItemsInput,
        FeedItemsOutput,
        FeedItem,
        NotifyInput,
        TaskInput,
        HostHttpRequest,
        HostHttpResponse,
        HostStorageRequest,
        HostStorageValue,
        HostLog
    ))
)]
pub struct PluginApiDoc;

/// The generated schema document, pretty-printed with a trailing newline.
pub fn schema_json() -> String {
    let mut text = PluginApiDoc::openapi().to_pretty_json().unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "se.example.viki"
name = "Viki"
version = "1.2.0"
abi = 1
min_mbl = "1.5.0"
kind = "wasm"
entry = "viki.wasm"
capabilities = ["online.search", "online.resolve"]
hosts = ["www.viki.com", "*.viki.io"]
license = "MIT"

[settings]
type = "object"
[settings.properties.apiKey]
type = "string"
secret = true
"#;

    fn with(field: &str, line: &str) -> String {
        GOOD.lines()
            .map(|l| if l.starts_with(&format!("{field} =")) { line } else { l })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn error(text: &str) -> String {
        match PluginManifestV1::from_toml(text) {
            Err(Error::Validation(msg)) => msg,
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn a_valid_manifest_parses() {
        let m = PluginManifestV1::from_toml(GOOD).unwrap();
        assert_eq!(m.capabilities, vec![Capability::OnlineSearch, Capability::OnlineResolve]);
        assert_eq!(m.kind, PluginKind::Wasm);
        assert!(m.supports_mbl("1.5.0") && m.supports_mbl("2.0.1"));
        assert!(!m.supports_mbl("1.4.5"));
        assert!(m.settings.unwrap()["properties"]["apiKey"]["secret"].as_bool().unwrap());
    }

    #[test]
    fn hosts_match_exactly_or_as_subdomains() {
        let m = PluginManifestV1::from_toml(GOOD).unwrap();
        assert!(m.allows_host("www.viki.com"));
        assert!(m.allows_host("api.viki.io"));
        assert!(!m.allows_host("viki.io"));
        assert!(!m.allows_host("viki.com"));
        assert!(!m.allows_host("evilviki.io"));
        assert!(!m.allows_host("www.viki.com.evil.net"));
    }

    #[test]
    fn broken_fields_are_named() {
        assert!(error(&with("id", "id = \"Viki\"")).starts_with("id:"));
        assert!(error(&with("id", "id = \"se..viki\"")).starts_with("id:"));
        assert!(error(&with("version", "version = \"1.2\"")).starts_with("version:"));
        assert!(error(&with("version", "version = \"01.2.0\"")).starts_with("version:"));
        assert!(error(&with("abi", "abi = 2")).starts_with("abi:"));
        assert!(error(&with("entry", "entry = \"../x.wasm\"")).starts_with("entry:"));
        assert!(error(&with("entry", "entry = \"/abs/x.wasm\"")).starts_with("entry:"));
        assert!(error(&with("entry", "entry = \"x.so\"")).starts_with("entry:"));
        assert!(error(&with("hosts", "hosts = [\"10.0.0.1\"]")).starts_with("hosts:"));
        assert!(error(&with("hosts", "hosts = [\"localhost\"]")).starts_with("hosts:"));
        assert!(error(&with("hosts", "hosts = [\"*\"]")).starts_with("hosts:"));
        assert!(error(&with("capabilities", "capabilities = []")).starts_with("capabilities:"));
        assert!(
            error(&with("capabilities", "capabilities = [\"task\", \"task\"]"))
                .starts_with("capabilities:")
        );
        assert!(error(&with("capabilities", "capabilities = [\"root\"]")).contains("manifest"));
        assert!(error(&format!("unknown = 1\n{GOOD}")).contains("unknown"));
    }

    #[test]
    fn external_plugins_have_no_entry_or_hosts() {
        let external = with("kind", "kind = \"external\"");
        assert!(error(&external).starts_with("entry:"));
        let external = with("entry", "");
        let external = external.replace("kind = \"wasm\"", "kind = \"external\"");
        assert!(error(&external).starts_with("hosts:"));
        let external = with("hosts", "").replace("entry = \"viki.wasm\"", "");
        let external = external.replace("kind = \"wasm\"", "kind = \"external\"");
        assert_eq!(PluginManifestV1::from_toml(&external).unwrap().kind, PluginKind::External);
    }

    #[test]
    fn extractors_declare_sites_and_need_resolve() {
        let manifest = include_str!("../../../plugins/ytdlp-extractor/mbl-plugin.toml");
        let m = PluginManifestV1::from_toml(manifest).unwrap();
        assert_eq!(m.kind, PluginKind::External);
        assert!(m.extracts_host("www.youtube.com"));
        assert!(m.extracts_host("youtu.be"));
        assert!(!m.extracts_host("www.youtube.com.evil.net"));
        let no_resolve = manifest.replace("[\"online.resolve\"]", "[\"online.search\"]");
        assert!(error(&no_resolve).starts_with("extracts:"));
        let bad = manifest.replace("\"youtu.be\"", "\"10.0.0.1\"");
        assert!(error(&bad).starts_with("extracts:"));
    }

    #[test]
    fn settings_must_be_an_object_schema() {
        let text = GOOD.replace("type = \"object\"", "type = \"string\"");
        assert!(error(&text).starts_with("settings:"));
    }

    #[test]
    fn oversized_manifests_are_refused() {
        let text = format!("{GOOD}\n#{}", "x".repeat(MAX_MANIFEST_BYTES));
        assert!(error(&text).contains("64 KiB"));
    }

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(parse_version("1.10.0"), Some((1, 10, 0)));
        assert!(parse_version("1.10.0") > parse_version("1.9.9"));
        assert_eq!(parse_version("2.0.0-beta.1"), Some((2, 0, 0)));
        assert_eq!(parse_version("1.0"), None);
        assert_eq!(parse_version("1.0.0.0"), None);
        assert_eq!(parse_version("a.b.c"), None);
    }

    #[test]
    fn capability_names_round_trip() {
        for cap in Capability::ALL {
            let json = serde_json::to_string(&cap).unwrap();
            assert_eq!(json, format!("\"{}\"", cap.as_str()));
            assert_eq!(serde_json::from_str::<Capability>(&json).unwrap(), cap);
            assert!(!cap.calls().is_empty());
        }
    }

    #[test]
    fn responses_carry_ok_or_error() {
        let ok: PluginResponse =
            serde_json::from_str(r#"{"ok":{"ratings":[{"source":"imdb","value":8.1,"max":10}]}}"#)
                .unwrap();
        let ratings: RatingsOutput = serde_json::from_value(ok.ok.unwrap()).unwrap();
        assert_eq!(ratings.ratings[0].source, "imdb");
        let err: PluginResponse = serde_json::from_str(
            r#"{"error":{"code":"rate_limited","message":"slow down","retryAfterMs":5000}}"#,
        )
        .unwrap();
        let err = err.error.unwrap();
        assert_eq!(err.code, PluginErrorCode::RateLimited);
        assert_eq!(err.retry_after_ms, Some(5000));
    }

    #[test]
    fn the_schema_lists_every_message() {
        let doc: serde_json::Value = serde_json::from_str(&schema_json()).unwrap();
        let schemas = doc["components"]["schemas"].as_object().unwrap();
        for name in ["PluginManifestV1", "PluginRequest", "Rating", "OnlineResolveOutput"] {
            assert!(schemas.contains_key(name), "{name} missing");
        }
    }
}
