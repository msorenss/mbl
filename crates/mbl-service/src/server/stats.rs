//! The statistics page: who watched what, when, on which devices and how it was delivered.

use mbl_core::time::now_ms;
use mbl_core::{Actor, Error, Result, UserId};
use mbl_db::Db;
use mbl_db::repo::stats::{
    self, StatsCount, StatsDay, StatsOnlinePlay, StatsOnlineTitle, StatsPlay, StatsRange,
    StatsTitle, StatsTotals, StatsUser,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// `GET /api/v1/stats` query.
#[derive(Debug, Clone, Default, Deserialize, IntoParams, ToSchema)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct StatsQuery {
    /// Days back from now (1–3650, default 30).
    pub days: Option<u32>,
    /// One user; members may only ask for themselves (and get their own when left out).
    pub user_id: Option<i64>,
    /// The viewer's offset from UTC in minutes (e.g. 60 in Stockholm in winter), for days
    /// and hours.
    pub utc_offset_minutes: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Statistics {
    pub days: u32,
    /// The user the numbers are for, or none for everyone.
    pub user_id: Option<UserId>,
    pub totals: StatsTotals,
    pub per_day: Vec<StatsDay>,
    /// Plays per hour of the day, 24 values.
    pub per_hour: Vec<i64>,
    /// Plays per day of the week, Monday first.
    pub per_weekday: Vec<i64>,
    /// The library's titles; those from WebTV are in `topOnline`.
    pub top_titles: Vec<StatsTitle>,
    /// The most played in WebTV. The totals, days, users, devices, methods and networks count
    /// the library and WebTV together.
    pub top_online: Vec<StatsOnlineTitle>,
    /// Empty when the numbers are for one user.
    pub top_users: Vec<StatsUser>,
    pub devices: Vec<StatsCount>,
    /// `directPlay`, `directStream`, `transcode`.
    pub methods: Vec<StatsCount>,
    /// Why plays were converted (reason codes such as `videoCodec`, `bitrate`).
    pub reasons: Vec<StatsCount>,
    /// `lan`, `tailnet`, `wan`.
    pub networks: Vec<StatsCount>,
    /// The library's latest plays; those in WebTV are in `recentOnline`.
    pub recent: Vec<StatsPlay>,
    pub recent_online: Vec<StatsOnlinePlay>,
}

#[derive(Debug, Clone)]
pub struct StatsService {
    db: Db,
}

impl StatsService {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn get(&self, actor: &Actor, q: &StatsQuery) -> Result<Statistics> {
        let days = q.days.unwrap_or(30).clamp(1, 3650);
        let user = match (actor.is_admin, q.user_id) {
            (true, id) => id.map(UserId),
            (false, None) => Some(actor.user_id),
            (false, Some(id)) if id == actor.user_id.0 => Some(actor.user_id),
            (false, Some(_)) => return Err(Error::Forbidden),
        };
        let offset = q.utc_offset_minutes.unwrap_or(0).clamp(-14 * 60, 14 * 60);
        let range = StatsRange {
            since_ms: now_ms() - i64::from(days) * DAY_MS,
            user,
            utc_offset_minutes: offset,
        };
        let db = &self.db;
        Ok(Statistics {
            days,
            user_id: user,
            totals: stats::totals(db, &range).await?,
            per_day: stats::by_day(db, &range).await?,
            per_hour: stats::by_hour(db, &range).await?,
            per_weekday: stats::by_weekday(db, &range).await?,
            top_titles: stats::top_titles(db, &range, 15).await?,
            top_online: stats::top_online(db, &range, 15).await?,
            top_users: if user.is_some() {
                Vec::new()
            } else {
                stats::top_users(db, &range).await?
            },
            devices: stats::by_device(db, &range).await?,
            methods: stats::by_method(db, &range).await?,
            reasons: stats::by_reason(db, &range).await?,
            networks: stats::by_network(db, &range).await?,
            recent: stats::recent(db, &range, 50).await?,
            recent_online: stats::recent_online(db, &range, 50).await?,
        })
    }
}

/// A short name for the device behind a User-Agent: `Chrome on Windows`, `Safari on iPhone`,
/// `Chromecast`, `MBL for Windows`, `MBL for Android` …
pub fn device_from_user_agent(ua: &str) -> Option<String> {
    let ua = ua.trim();
    if ua.is_empty() {
        return None;
    }
    let has = |s: &str| ua.contains(s);
    if has("CrKey") {
        return Some("Chromecast".into());
    }
    if has("MBLWindows") {
        return Some("MBL for Windows".into());
    }
    if has("MBLSteamVR") {
        return Some("MBL VR".into());
    }
    if has("MBLAndroid") || has("se.mbl.android") {
        return Some(if has("Android TV") || has("AFT") {
            "MBL for Android TV".into()
        } else if has("Quest") {
            "MBL for Quest".into()
        } else {
            "MBL for Android".into()
        });
    }
    let os = if has("iPhone") {
        "iPhone"
    } else if has("iPad") {
        "iPad"
    } else if has("Android") {
        "Android"
    } else if has("Windows") {
        "Windows"
    } else if has("CrOS") {
        "ChromeOS"
    } else if has("Mac OS X") || has("Macintosh") {
        "Mac"
    } else if has("Tizen") {
        "Samsung TV"
    } else if has("Web0S") || has("webOS") {
        "LG TV"
    } else if has("Linux") {
        "Linux"
    } else {
        ""
    };
    let browser = if has("Edg/") {
        "Edge"
    } else if has("OPR/") {
        "Opera"
    } else if has("Firefox/") {
        "Firefox"
    } else if has("Chrome/") || has("CriOS/") {
        "Chrome"
    } else if has("Safari/") {
        "Safari"
    } else {
        ""
    };
    match (browser, os) {
        ("", "") => Some(ua.split(['/', ' ']).next().unwrap_or(ua).chars().take(40).collect()),
        ("", os) => Some(os.to_owned()),
        (b, "") => Some(b.to_owned()),
        (b, os) => Some(format!("{b} on {os}")),
    }
}

#[cfg(test)]
mod tests {
    use super::device_from_user_agent as d;

    #[test]
    fn user_agents_become_short_device_names() {
        assert_eq!(
            d("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36 Edg/131.0").as_deref(),
            Some("Edge on Windows")
        );
        assert_eq!(
            d("Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1").as_deref(),
            Some("Safari on iPhone")
        );
        assert_eq!(
            d("Mozilla/5.0 (X11; Linux aarch64; rv:128.0) Gecko/20100101 Firefox/128.0").as_deref(),
            Some("Firefox on Linux")
        );
        assert_eq!(
            d("Mozilla/5.0 (X11; Linux armv7l) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/114.0 Safari/537.36 CrKey/1.56.500000").as_deref(),
            Some("Chromecast")
        );
        assert_eq!(d("curl/8.5.0").as_deref(), Some("curl"));
        assert_eq!(d("  "), None);
    }

    #[test]
    fn mbls_own_apps_have_their_own_names() {
        for (ua, name) in [
            ("MBLAndroid/0.4.8 (Android 16)", "MBL for Android"),
            ("MBLAndroid/0.4.8 (Android TV; Android 14)", "MBL for Android TV"),
            ("MBLAndroid/0.1.14 (Quest; Android 14)", "MBL for Quest"),
            ("MBLSteamVR/0.1", "MBL VR"),
            // An older app on a Quest does not say which app it is.
            ("Dalvik/2.1.0 (Linux; U; Android 14; Quest 3 Build/X)", "Android"),
        ] {
            assert_eq!(d(ua).as_deref(), Some(name), "{ua}");
        }
    }
}
