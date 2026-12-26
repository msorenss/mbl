//! What a search says about a video besides its title: length, channel, date and picture. The
//! picture is fetched and made small here, so that apps never connect to the sites themselves.
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use mbl_core::online::{OnlineAvailability as Availability, OnlineSource};
use mbl_core::{Actor, Error, Result};
use reqwest::Url;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use tokio::sync::{Mutex, Semaphore};

use super::http::public_url;
use super::songs::youtube_video_id;
use super::{Hit, OnlineService, metadata};

const REMEMBERED: usize = 2000;
/// Pictures are 10–30 kB, so this is a few megabytes at most.
const PICTURES: usize = 200;
const WIDTH: u32 = 480;
const MAX_DOWNLOAD: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
struct Known {
    duration_ms: Option<u64>,
    channel: Option<String>,
    published_at: Option<i64>,
    picture: Option<Url>,
}

/// A map that forgets its oldest entry when it is full.
#[derive(Debug)]
struct Bounded<T> {
    entries: HashMap<String, T>,
    order: VecDeque<String>,
    most: usize,
}

impl<T> Bounded<T> {
    fn new(most: usize) -> Self {
        Self { entries: HashMap::new(), order: VecDeque::new(), most }
    }

    fn insert(&mut self, key: String, value: T) {
        if self.entries.insert(key.clone(), value).is_none() {
            self.order.push_back(key);
            if self.order.len() > self.most
                && let Some(oldest) = self.order.pop_front()
            {
                self.entries.remove(&oldest);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Details {
    known: Arc<Mutex<Bounded<Known>>>,
    pictures: Arc<Mutex<Bounded<Arc<Vec<u8>>>>>,
    fetches: Arc<Semaphore>,
}

impl Default for Details {
    fn default() -> Self {
        Self {
            known: Arc::new(Mutex::new(Bounded::new(REMEMBERED))),
            pictures: Arc::new(Mutex::new(Bounded::new(PICTURES))),
            fetches: Arc::new(Semaphore::new(4)),
        }
    }
}

impl OnlineService {
    /// Remembers what a hit said about the page with this source id.
    pub(super) async fn remember_details(&self, id: &str, hit: &Hit) {
        let known = Known {
            duration_ms: hit.duration_ms,
            channel: hit
                .channel
                .as_deref()
                .map(|c| metadata::text(c, 200))
                .filter(|c| !c.is_empty()),
            published_at: hit.published_at,
            picture: hit.thumbnail.as_deref().and_then(picture_url),
        };
        let empty = known.duration_ms.is_none()
            && known.channel.is_none()
            && known.published_at.is_none()
            && known.picture.is_none();
        if !empty {
            self.details.known.lock().await.insert(id.to_owned(), known);
        }
    }

    /// Fills in what is known about a source, its picture, and whether it plays at once.
    pub(super) async fn add_details(&self, source: &mut OnlineSource) {
        let known = self.details.known.lock().await.entries.get(&source.id).cloned();
        let known = known.unwrap_or_default();
        source.duration_ms = known.duration_ms.or(source.duration_ms);
        source.channel = known.channel.or(source.channel.take());
        source.published_at = known.published_at.or(source.published_at);
        let video = youtube_video_id(&source.url);
        source.thumbnail = match &video {
            Some(id) => Some(format!("yt-{id}")),
            None => known.picture.map(|_| source.id.clone()),
        }
        .map(|key| format!("/api/v1/online/thumbnails/{key}"));
        source.can_play = match source.availability {
            Availability::MediaDetected => source.media_url.is_some(),
            Availability::ExternalPlayer => true,
            _ => video.is_some() && !self.youtube_plugins().await.is_empty(),
        };
    }

    pub(super) async fn picture_of(&self, id: &str) -> Option<String> {
        let known = self.details.known.lock().await;
        known.entries.get(id).and_then(|k| k.picture.as_ref()).map(Url::to_string)
    }

    /// Takes back what was kept with a saved video, unless a later search said more.
    pub(super) async fn recall_details(&self, source: &OnlineSource, picture: Option<&str>) {
        let Some(picture) = picture.and_then(picture_url) else {
            return;
        };
        let mut known = self.details.known.lock().await;
        if !known.entries.contains_key(&source.id) {
            let kept = Known {
                duration_ms: source.duration_ms,
                channel: source.channel.clone(),
                published_at: source.published_at,
                picture: Some(picture),
            };
            known.insert(source.id.clone(), kept);
        }
    }

    /// The picture behind [`OnlineSource::thumbnail`], as a small JPEG.
    pub async fn thumbnail(&self, actor: &Actor, key: &str) -> Result<Arc<Vec<u8>>> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        if let Some(picture) = self.details.pictures.lock().await.entries.get(key) {
            return Ok(picture.clone());
        }
        let url = match key.strip_prefix("yt-") {
            Some(id) => {
                youtube_video_id(&format!("https://youtu.be/{id}"))
                    .filter(|found| found == id)
                    .ok_or(Error::NotFound)?;
                Url::parse(&format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")).ok()
            }
            None => {
                let known = self.details.known.lock().await;
                known.entries.get(key).and_then(|k| k.picture.clone())
            }
        }
        .ok_or(Error::NotFound)?;
        // A list asks for all its pictures at once; none is worth waiting long for.
        let fetch = async {
            let _turn = self.details.fetches.acquire().await.map_err(Error::internal)?;
            self.http.fetch(url, MAX_DOWNLOAD, false).await
        };
        let answer = tokio::time::timeout(Duration::from_secs(12), fetch)
            .await
            .map_err(|_| Error::NotFound)?
            .map_err(|_| Error::NotFound)?;
        if answer.status != 200 {
            return Err(Error::NotFound);
        }
        let small =
            tokio::task::spawn_blocking(move || mbl_images::small_jpeg(&answer.body, WIDTH))
                .await
                .map_err(Error::internal)?
                .map_err(|_| Error::NotFound)?;
        let small = Arc::new(small);
        self.details.pictures.lock().await.insert(key.to_owned(), small.clone());
        Ok(small)
    }
}

/// A search engine's picture address, some of which leave out the scheme.
fn picture_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
    let full = if raw.starts_with("//") { format!("https:{raw}") } else { raw.to_owned() };
    public_url(&full).ok()
}

/// `3:45`, `1:02:03`, or seconds as a number.
fn length_ms(value: &Value) -> Option<u64> {
    let seconds = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(text) => {
            let parts: Vec<u32> =
                text.trim().split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
            if !(2..=3).contains(&parts.len()) {
                return None;
            }
            parts.iter().fold(0.0, |all, part| all * 60.0 + f64::from(*part))
        }
        _ => return None,
    };
    (seconds > 0.0 && seconds < 86_400.0).then_some((seconds * 1000.0) as u64)
}

/// A date with or without a time and a time zone; without one it is taken as UTC.
fn date_ms(value: &Value) -> Option<i64> {
    let text = value.as_str()?.trim().replace(' ', "T");
    let parse = |text: &str| {
        time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()
    };
    let date = parse(&text)
        .or_else(|| parse(&format!("{text}Z")))
        .or_else(|| parse(&format!("{text}T00:00:00Z")))?;
    Some(mbl_core::time::to_ms(date))
}

// Search engines leave these out, send null or another type; that must not cost the whole answer.
pub(super) fn length<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<u64>, D::Error> {
    Ok(length_ms(&Value::deserialize(d)?))
}
pub(super) fn date<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<i64>, D::Error> {
    Ok(date_ms(&Value::deserialize(d)?))
}
pub(super) fn words<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    Ok(Value::deserialize(d)?.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use serde_json::json;

    use super::*;

    #[test]
    fn lengths_and_dates_are_read_as_search_engines_write_them() {
        assert_eq!(length_ms(&json!("3:45")), Some(225_000));
        assert_eq!(length_ms(&json!("1:02:03")), Some(3_723_000));
        assert_eq!(length_ms(&json!(169.0)), Some(169_000));
        for none in [json!(null), json!(""), json!("LIVE"), json!("45"), json!(0), json!([])] {
            assert_eq!(length_ms(&none), None, "{none}");
        }
        let day = 1_714_521_600_000;
        for text in [
            "2024-05-01",
            "2024-05-01T00:00:00",
            "2024-05-01 00:00:00",
            "2024-05-01T02:00:00+02:00",
        ] {
            assert_eq!(date_ms(&json!(text)), Some(day), "{text}");
        }
        assert_eq!(date_ms(&json!("last week")), None);
    }

    #[test]
    fn pictures_come_from_public_addresses_only() {
        assert_eq!(
            picture_url("//img.example.com/a.jpg").unwrap().as_str(),
            "https://img.example.com/a.jpg"
        );
        for bad in [
            "",
            "/image_proxy?url=x",
            "http://192.168.1.1/a.jpg",
            "file:///etc/passwd",
            "data:image/png;base64,AA",
        ] {
            assert!(picture_url(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_full_map_forgets_the_oldest() {
        let mut map = Bounded::new(2);
        for key in ["a", "b", "a", "c"] {
            map.insert(key.to_owned(), ());
        }
        assert!(!map.entries.contains_key("a"));
        assert_eq!((map.entries.len(), map.order.len()), (2, 2));
    }
}
