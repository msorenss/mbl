//! What is sent, and where. No network here, so it is tested natively.

use serde_json::{Value, json};

pub struct Target {
    pub service: &'static str,
    pub url: String,
    pub body: Value,
}

/// The message for an event, or `None` for one not worth telling.
pub fn text(event: &str, payload: &Value) -> Option<String> {
    let text = |key: &str| payload[key].as_str().filter(|t| !t.is_empty());
    let library = text("library").unwrap_or("a library");
    let user = payload["user"]["username"].as_str().unwrap_or("Someone");
    Some(match event {
        "test" => format!("✅ {}", text("message").unwrap_or("Test message from MBL")),
        "media.added" => match payload["count"].as_i64()? {
            ..=0 => return None,
            1 => format!("🆕 One new title in {library}"),
            n => format!("🆕 {n} new titles in {library}"),
        },
        "library.unavailable" => format!("⚠️ {library} cannot be reached"),
        "movienight.scheduled" => {
            let minutes = (payload["startsAt"].as_i64()? - payload["timestamp"].as_i64()?) / 60_000;
            format!(
                "🍿 {} has planned a movie night {}",
                text("host").unwrap_or("Someone"),
                when(minutes)
            )
        }
        "movienight.decided" => format!("🎬 Movie night: {}", text("title")?),
        "playback.started" => format!("▶️ {user} started {}", title(&payload["item"])?),
        "playback.stopped" if payload["completed"] == true => {
            format!("🏁 {user} watched {}", title(&payload["item"])?)
        }
        _ => return None,
    })
}

fn when(minutes: i64) -> String {
    match minutes {
        ..=1 => "that starts now".into(),
        2..=119 => format!("in {minutes} minutes"),
        120..=2879 => format!("in {} hours", minutes / 60),
        _ => format!("in {} days", minutes / 1440),
    }
}

/// `Show – S2E5 – Title`, or `Film (2024)`.
fn title(item: &Value) -> Option<String> {
    let name = item["title"].as_str()?;
    if let (Some(show), Some(season), Some(episode)) =
        (item["show"].as_str(), item["season"].as_i64(), item["episode"].as_i64())
    {
        return Some(format!("{show} – S{season}E{episode} – {name}"));
    }
    Some(match item["year"].as_i64() {
        Some(year) => format!("{name} ({year})"),
        None => name.to_owned(),
    })
}

/// Where `text` goes with these settings; the error says what is missing.
pub fn targets(settings: &Value, text: &str) -> Result<Vec<Target>, String> {
    let setting = |key: &str| settings[key].as_str().map(str::trim).filter(|v| !v.is_empty());
    let mut out = Vec::new();
    if let Some(url) = setting("discordWebhook") {
        let secret = url
            .strip_prefix("https://discord.com/api/webhooks/")
            .filter(|rest| rest.chars().all(|c| c.is_ascii_alphanumeric() || "/_-".contains(c)))
            .ok_or("The Discord address must start with https://discord.com/api/webhooks/")?;
        out.push(Target {
            service: "Discord",
            url: format!("https://discord.com/api/webhooks/{secret}"),
            // A title like "@everyone" must not call on anybody.
            body: json!({"content": text, "allowed_mentions": {"parse": []}}),
        });
    }
    match (setting("telegramToken"), setting("telegramChat")) {
        (Some(token), Some(chat)) => {
            if !token.chars().all(|c| c.is_ascii_alphanumeric() || ":_-".contains(c)) {
                return Err("The Telegram token has characters a token does not have".into());
            }
            out.push(Target {
                service: "Telegram",
                url: format!("https://api.telegram.org/bot{token}/sendMessage"),
                body: json!({"chat_id": chat, "text": text}),
            });
        }
        (None, None) => {}
        _ => return Err("Telegram needs both the bot token and the chat ID".into()),
    }
    if out.is_empty() {
        return Err("Fill in a Discord webhook or a Telegram bot".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(event: &str, payload: Value) -> String {
        text(event, &payload).unwrap_or_default()
    }

    #[test]
    fn events_become_short_messages() {
        assert_eq!(
            said("media.added", json!({"library": "Films", "count": 3})),
            "🆕 3 new titles in Films"
        );
        assert_eq!(
            said("media.added", json!({"library": "Films", "count": 1})),
            "🆕 One new title in Films"
        );
        assert_eq!(said("media.added", json!({"count": 0})), "");
        // The folder's path stays at home.
        assert_eq!(
            said("library.unavailable", json!({"library": "Films", "path": "/mnt/secret"})),
            "⚠️ Films cannot be reached"
        );
        let night = |ms: i64| json!({"host": "Ann", "timestamp": 0, "startsAt": ms});
        assert_eq!(
            said("movienight.scheduled", night(3 * 3_600_000)),
            "🍿 Ann has planned a movie night in 3 hours"
        );
        assert_eq!(
            said("movienight.scheduled", night(0)),
            "🍿 Ann has planned a movie night that starts now"
        );
        assert_eq!(said("movienight.decided", json!({"title": null})), "");
        let episode =
            json!({"title": "Pilot", "show": "Show", "season": 1, "episode": 2, "year": 2020});
        let user = json!({"username": "bo"});
        assert_eq!(
            said("playback.started", json!({"user": user, "item": episode})),
            "▶️ bo started Show – S1E2 – Pilot"
        );
        let film = json!({"title": "Film", "year": 2020});
        assert_eq!(
            said("playback.stopped", json!({"user": user, "item": film, "completed": true})),
            "🏁 bo watched Film (2020)"
        );
        assert_eq!(
            said("playback.stopped", json!({"user": user, "item": film, "completed": false})),
            ""
        );
        assert_eq!(said("library.scan_completed", json!({"library": "Films"})), "");
    }

    #[test]
    fn settings_decide_where_it_goes() {
        let discord = json!({"discordWebhook": " https://discord.com/api/webhooks/1/a-b_C "});
        let to = targets(&discord, "@everyone").unwrap();
        assert_eq!(to[0].url, "https://discord.com/api/webhooks/1/a-b_C");
        assert_eq!(to[0].body["allowed_mentions"], json!({"parse": []}));
        let both = json!({"discordWebhook": "https://discord.com/api/webhooks/1/a",
            "telegramToken": "12:ab", "telegramChat": "-100"});
        let to = targets(&both, "hi").unwrap();
        assert_eq!(to[1].url, "https://api.telegram.org/bot12:ab/sendMessage");
        assert_eq!(to[1].body, json!({"chat_id": "-100", "text": "hi"}));
        for bad in [
            json!({}),
            json!({"discordWebhook": "https://evil.example/api/webhooks/1/a"}),
            json!({"discordWebhook": "https://discord.com/api/webhooks/1/a?wait=1"}),
            json!({"telegramToken": "12:ab"}),
            json!({"telegramToken": "12/../x", "telegramChat": "1"}),
        ] {
            assert!(targets(&bad, "hi").is_err(), "{bad}");
        }
    }
}
