//! A remote for what a person plays on Spotify: what plays and where, play and pause, the next
//! song, the volume and the device (Spotify Connect). The sound stays between Spotify and the
//! device. Only Premium subscribers can control it.
//!
//! Spotify's design rules want other apps' progress bar without seeking, so there is none here.

use mbl_core::{Actor, Error, Result};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::{
    App, SAVED, SCOPE_CONTROL, SCOPE_PLAY_HERE, SpotifyService, answer, form, has_scope, link, text,
};
use mbl_db::repo::spotify as repo;

/// A phone, computer, speaker or TV with Spotify.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyDevice {
    /// Missing for a device that cannot be chosen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    /// Spotify's word for what it is, such as `smartphone` or `speaker`.
    pub kind: String,
    pub active: bool,
    /// It takes no commands from other apps.
    pub restricted: bool,
    /// 0–100; missing when the volume cannot be set from here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<i64>,
}

/// The song or podcast episode that plays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyNowPlaying {
    pub title: String,
    /// The artists, or the podcast.
    pub by: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// The cover, on Spotify's servers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// It on Spotify.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
}

/// Which buttons Spotify accepts right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyControls {
    pub play: bool,
    pub pause: bool,
    pub next: bool,
    pub previous: bool,
}

/// What Spotify plays for the person; without a device nothing does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyPlayerState {
    pub playing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<SpotifyDevice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<SpotifyNowPlaying>,
    pub progress_ms: i64,
    pub controls: SpotifyControls,
}

/// One press on the remote.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum SpotifyCommand {
    /// Go on playing.
    Play,
    Pause,
    Next,
    Previous,
    Volume {
        /// 0–100.
        percent: u8,
    },
    /// Move the sound to another device.
    #[serde(rename_all = "camelCase")]
    Transfer {
        device_id: String,
        /// Start playing there; otherwise it goes on as it was.
        #[serde(default)]
        play: bool,
    },
    /// Play one of the person's playlists, on the device or on the active one.
    #[serde(rename_all = "camelCase")]
    Playlist {
        playlist_id: String,
        #[serde(default)]
        device_id: Option<String>,
    },
}

/// The caller's access to Spotify for Spotify's own player in their browser.
#[derive(Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyPlayerToken {
    pub token: String,
    /// It works until then (ms); the player asks for a new one.
    pub expires_at: i64,
}

fn device(value: &Value) -> Option<SpotifyDevice> {
    Some(SpotifyDevice {
        name: text(&value["name"])?,
        id: text(&value["id"]),
        kind: text(&value["type"]).unwrap_or_default().to_lowercase(),
        active: value["is_active"].as_bool().unwrap_or(false),
        restricted: value["is_restricted"].as_bool().unwrap_or(false),
        volume: value["volume_percent"]
            .as_i64()
            .filter(|_| value["supports_volume"].as_bool() != Some(false)),
    })
}

/// The smallest cover that is still sharp in the remote; Spotify lists the largest first.
fn cover(images: &Value) -> Option<String> {
    let images = images.as_array()?;
    let sharp = images.iter().rev().find(|i| i["width"].as_i64().is_some_and(|w| w >= 250));
    link(&sharp.or(images.first())?["url"])
}

fn now_playing(item: &Value) -> Option<SpotifyNowPlaying> {
    let episode = item["type"].as_str() == Some("episode");
    let by = if episode {
        text(&item["show"]["name"]).into_iter().collect()
    } else {
        item["artists"]
            .as_array()
            .map(|a| a.iter().filter_map(|a| text(&a["name"])).collect())
            .unwrap_or_default()
    };
    Some(SpotifyNowPlaying {
        title: text(&item["name"])?,
        by,
        album: text(&item["album"]["name"]),
        image: cover(&item["images"]).or_else(|| cover(&item["album"]["images"])),
        url: link(&item["external_urls"]["spotify"]),
        duration_ms: item["duration_ms"].as_i64(),
    })
}

fn state(body: &Value) -> SpotifyPlayerState {
    let device = device(&body["device"]);
    let playing = body["is_playing"].as_bool().unwrap_or(false);
    let takes_commands = device.as_ref().is_some_and(|d| !d.restricted);
    let allowed =
        |what: &str| takes_commands && body["actions"]["disallows"][what].as_bool() != Some(true);
    SpotifyPlayerState {
        playing,
        item: now_playing(&body["item"]),
        progress_ms: body["progress_ms"].as_i64().unwrap_or(0).max(0),
        controls: SpotifyControls {
            play: !playing && allowed("resuming"),
            pause: playing && allowed("pausing"),
            next: allowed("skipping_next"),
            previous: allowed("skipping_prev"),
        },
        device,
    }
}

fn device_id(id: &str) -> Result<&str> {
    let fine = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    if id.is_empty() || id.len() > 128 || !id.bytes().all(fine) {
        return Err(Error::Validation("unknown Spotify device".into()));
    }
    Ok(id)
}

/// What Spotify's refusal of a command means for the person.
fn command_answer(status: u16, body: &Value) -> Result<()> {
    match (status, body["error"]["reason"].as_str()) {
        (200..=299, _) => Ok(()),
        (403, Some("PREMIUM_REQUIRED")) => Err(Error::Validation(
            "Spotify lets only Premium subscribers control playback from other apps".into(),
        )),
        (403, _) => Err(Error::Conflict("Spotify does not allow that right now".into())),
        (404, _) => Err(Error::Conflict(
            "Spotify is not open anywhere; start it on a phone, computer or speaker first".into(),
        )),
        _ => Err(Error::External(format!("Spotify answered HTTP {status}"))),
    }
}

impl SpotifyService {
    async fn require_control(&self, actor: &Actor) -> Result<App> {
        let app = self.require_app(actor).await?;
        let account = repo::account(&self.db, actor.user_id).await?;
        if account.is_some_and(|a| !has_scope(&a.scopes, SCOPE_CONTROL)) {
            return Err(Error::Conflict(
                "Connect Spotify again to let MBL control what it plays".into(),
            ));
        }
        Ok(app)
    }

    /// What Spotify plays for the caller, on any device.
    pub async fn player(&self, actor: &Actor) -> Result<SpotifyPlayerState> {
        let app = self.require_control(actor).await?;
        let path = "/me/player?additional_types=track,episode";
        let (status, body) = self.call_as(&app, actor.user_id, Method::GET, path, None).await?;
        // Nothing has played for a while: an empty answer.
        Ok(state(&if status == 204 { Value::Null } else { answer(status, body)? }))
    }

    /// The caller's devices with Spotify open.
    pub async fn devices(&self, actor: &Actor) -> Result<Vec<SpotifyDevice>> {
        let app = self.require_control(actor).await?;
        let body = self.read(&app, actor.user_id, "/me/player/devices").await?;
        Ok(body["devices"]
            .as_array()
            .map(|d| d.iter().filter_map(device).collect())
            .unwrap_or_default())
    }

    /// For Spotify's own player in the caller's browser, where an administrator allows it.
    pub async fn player_token(&self, actor: &Actor) -> Result<SpotifyPlayerToken> {
        let app = self.require_app(actor).await?;
        if !self.browser_player().await? {
            return Err(Error::Conflict(
                "Playing Spotify in the browser is turned off on this server".into(),
            ));
        }
        let account = self.signed_in(&app, actor.user_id, None).await?;
        if !has_scope(&account.scopes, SCOPE_PLAY_HERE) {
            return Err(Error::Conflict("Connect Spotify again to play in this browser".into()));
        }
        Ok(SpotifyPlayerToken { token: account.access_token, expires_at: account.expires_at })
    }

    pub async fn command(&self, actor: &Actor, command: SpotifyCommand) -> Result<()> {
        let app = self.require_control(actor).await?;
        let (method, path, body) = match command {
            SpotifyCommand::Play => (Method::PUT, "/me/player/play".to_owned(), None),
            SpotifyCommand::Pause => (Method::PUT, "/me/player/pause".to_owned(), None),
            SpotifyCommand::Next => (Method::POST, "/me/player/next".to_owned(), None),
            SpotifyCommand::Previous => (Method::POST, "/me/player/previous".to_owned(), None),
            SpotifyCommand::Volume { percent } => {
                if percent > 100 {
                    return Err(Error::Validation("the volume goes from 0 to 100".into()));
                }
                let path = format!("/me/player/volume?volume_percent={percent}");
                (Method::PUT, path, None)
            }
            SpotifyCommand::Transfer { device_id: id, play } => {
                let body = json!({ "device_ids": [device_id(&id)?], "play": play });
                (Method::PUT, "/me/player".to_owned(), Some(body))
            }
            SpotifyCommand::Playlist { playlist_id, device_id: on } => {
                if playlist_id == SAVED
                    || playlist_id.is_empty()
                    || playlist_id.len() > 64
                    || !playlist_id.bytes().all(|b| b.is_ascii_alphanumeric())
                {
                    return Err(Error::Validation("open this list in Spotify instead".into()));
                }
                let path = match on {
                    Some(id) => {
                        format!("/me/player/play?{}", form(&[("device_id", device_id(&id)?)])?)
                    }
                    None => "/me/player/play".to_owned(),
                };
                let body = json!({ "context_uri": format!("spotify:playlist:{playlist_id}") });
                (Method::PUT, path, Some(body))
            }
        };
        let (status, answer) =
            self.call_as(&app, actor.user_id, method, &path, body.as_ref()).await?;
        command_answer(status, &answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_says_what_plays_and_which_buttons_work() {
        let body = json!({ "is_playing": true, "progress_ms": 1500,
            "device": { "id": "d1", "name": "Kitchen", "type": "Speaker", "is_active": true,
                "is_restricted": false, "volume_percent": 40, "supports_volume": true },
            "actions": { "disallows": { "skipping_prev": true, "resuming": true } },
            "item": { "type": "track", "name": "Blue Door", "artists": [{ "name": "Nobody" }],
                "duration_ms": 200_000, "album": { "name": "Doors", "images": [
                    { "url": "https://i.scdn.co/image/640", "width": 640 },
                    { "url": "https://i.scdn.co/image/300", "width": 300 },
                    { "url": "https://i.scdn.co/image/64", "width": 64 }] } } });
        let read = state(&body);
        let item = read.item.unwrap();
        assert_eq!((item.title.as_str(), item.by.len()), ("Blue Door", 1));
        assert_eq!(item.image.as_deref(), Some("https://i.scdn.co/image/300"));
        assert_eq!(read.device.unwrap().volume, Some(40));
        let controls = SpotifyControls { play: false, pause: true, next: true, previous: false };
        assert_eq!(read.controls, controls);
    }

    #[test]
    fn nothing_works_without_a_device_or_on_a_restricted_one() {
        let none = SpotifyControls { play: false, pause: false, next: false, previous: false };
        assert_eq!(state(&Value::Null).controls, none);
        let body = json!({ "is_playing": false, "item": null, "device": { "id": null,
            "name": "TV", "type": "TV", "is_restricted": true, "volume_percent": 10,
            "supports_volume": false } });
        let read = state(&body);
        assert_eq!((read.controls, read.item), (none, None));
        assert_eq!(read.device.unwrap().volume, None);
    }

    #[test]
    fn a_podcast_is_shown_with_its_show() {
        let item = json!({ "type": "episode", "name": "A talk", "show": { "name": "Talks" },
            "images": [{ "url": "https://i.scdn.co/image/1", "width": null }] });
        let read = now_playing(&item).unwrap();
        assert_eq!(read.by, ["Talks"]);
        assert_eq!(read.image.as_deref(), Some("https://i.scdn.co/image/1"));
    }
}
