//! OMDb's answer as MBL ratings (testable without WASM).
use serde_json::{Value, json};

/// `tt` and digits only.
pub fn imdb_id(raw: &str) -> Option<&str> {
    let ok = raw.len() >= 7
        && raw.len() <= 12
        && raw.starts_with("tt")
        && raw[2..].bytes().all(|b| b.is_ascii_digit());
    ok.then_some(raw)
}

/// The request address for one title.
pub fn url(imdb: &str, key: &str) -> String {
    let key: String = key.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("https://www.omdbapi.com/?i={imdb}&apikey={key}")
}

fn number(text: &str) -> Option<f64> {
    text.trim().replace(',', "").parse().ok()
}

/// `{"ratings": [...]}` from OMDb's JSON; an error text when OMDb refused.
pub fn ratings(imdb: &str, body: &Value) -> Result<Value, String> {
    if body["Response"].as_str() == Some("False") {
        let why = body["Error"].as_str().unwrap_or("OMDb refused the request");
        if why.contains("not found") {
            return Ok(json!({ "ratings": [] }));
        }
        return Err(why.to_owned());
    }
    let mut out = Vec::new();
    if let Some(value) = body["imdbRating"].as_str().and_then(number) {
        let mut r = json!({
            "source": "imdb", "value": value, "max": 10.0,
            "url": format!("https://www.imdb.com/title/{imdb}/"),
        });
        if let Some(votes) = body["imdbVotes"].as_str().and_then(number) {
            r["votes"] = json!(votes as u64);
        }
        out.push(r);
    }
    for entry in body["Ratings"].as_array().into_iter().flatten() {
        let value = entry["Value"].as_str().unwrap_or("");
        match entry["Source"].as_str() {
            Some("Rotten Tomatoes") => {
                if let Some(v) = value.strip_suffix('%').and_then(number) {
                    out.push(json!({ "source": "rt_critics", "value": v, "max": 100.0 }));
                }
            }
            Some("Metacritic") => {
                if let Some(v) = value.split('/').next().and_then(number) {
                    out.push(json!({ "source": "metacritic", "value": v, "max": 100.0 }));
                }
            }
            _ => {}
        }
    }
    Ok(json!({ "ratings": out }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omdb_answers_become_ratings() {
        let body = json!({
            "Response": "True", "imdbRating": "8.3", "imdbVotes": "1,234,567",
            "Ratings": [
                {"Source": "Internet Movie Database", "Value": "8.3/10"},
                {"Source": "Rotten Tomatoes", "Value": "87%"},
                {"Source": "Metacritic", "Value": "76/100"}
            ]
        });
        let r = ratings("tt0113277", &body).unwrap();
        assert_eq!(r["ratings"][0]["value"], 8.3);
        assert_eq!(r["ratings"][0]["votes"], 1_234_567);
        assert_eq!(r["ratings"][1], json!({"source": "rt_critics", "value": 87.0, "max": 100.0}));
        assert_eq!(r["ratings"][2]["value"], 76.0);
        let none = json!({"Response": "True", "imdbRating": "N/A", "Ratings": []});
        assert_eq!(ratings("tt1", &none).unwrap(), json!({"ratings": []}));
        let missing = json!({"Response": "False", "Error": "Incorrect IMDb ID."});
        assert!(ratings("tt1", &missing).is_err());
        let unknown = json!({"Response": "False", "Error": "Movie not found!"});
        assert_eq!(ratings("tt1", &unknown).unwrap(), json!({"ratings": []}));
    }

    #[test]
    fn ids_and_keys_are_cleaned() {
        assert_eq!(imdb_id("tt0113277"), Some("tt0113277"));
        assert_eq!(imdb_id("tt01&x=1"), None);
        assert_eq!(url("tt0113277", "ab12&z"), "https://www.omdbapi.com/?i=tt0113277&apikey=ab12z");
    }
}
