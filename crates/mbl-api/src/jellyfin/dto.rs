//! MBL rows as Jellyfin's `BaseItemDto` and friends (PascalCase JSON).

use mbl_core::{LibraryKind, MediaKind};
use mbl_db::repo::jellyfin::JfItem;
use mbl_db::repo::libraries::Library;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;

use super::ids::{IdKind, encode, ticks};

pub fn iso_from_ms(ms: i64) -> Option<String> {
    mbl_core::time::from_ms(ms)?.format(&Rfc3339).ok()
}

/// `YYYY-MM-DD` (or a longer ISO date) as Jellyfin's date-time.
fn iso_date(date: &str) -> Option<String> {
    let day = date.get(..10)?;
    let ok = day.len() == 10
        && day
            .bytes()
            .enumerate()
            .all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    ok.then(|| format!("{day}T00:00:00.0000000Z"))
}

pub fn type_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie => "Movie",
        MediaKind::Show => "Series",
        MediaKind::Season => "Season",
        MediaKind::Episode => "Episode",
        MediaKind::Artist => "MusicArtist",
        MediaKind::Album => "MusicAlbum",
        MediaKind::Track => "Audio",
        MediaKind::Photo => "Photo",
        MediaKind::Collection => "BoxSet",
        MediaKind::Extra => "Video",
        MediaKind::Audiobook => "MusicAlbum",
        MediaKind::Book => "Book",
    }
}

/// Jellyfin item types (`IncludeItemTypes`) as MBL kinds; unknown types give none.
pub fn kinds_for(type_name: &str) -> &'static [MediaKind] {
    match type_name.to_ascii_lowercase().as_str() {
        "movie" => &[MediaKind::Movie],
        "series" => &[MediaKind::Show],
        "season" => &[MediaKind::Season],
        "episode" => &[MediaKind::Episode],
        "musicartist" => &[MediaKind::Artist],
        "musicalbum" => &[MediaKind::Album],
        "audio" => &[MediaKind::Track],
        "photo" => &[MediaKind::Photo],
        "boxset" => &[MediaKind::Collection],
        "book" => &[MediaKind::Book],
        "video" | "trailer" => &[MediaKind::Extra],
        _ => &[],
    }
}

fn media_type(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie | MediaKind::Episode | MediaKind::Extra => "Video",
        MediaKind::Track => "Audio",
        MediaKind::Photo => "Photo",
        _ => "Unknown",
    }
}

fn is_folder(kind: MediaKind) -> bool {
    matches!(
        kind,
        MediaKind::Show
            | MediaKind::Season
            | MediaKind::Artist
            | MediaKind::Album
            | MediaKind::Collection
            | MediaKind::Audiobook
    )
}

pub fn collection_type(kind: LibraryKind) -> &'static str {
    match kind {
        LibraryKind::Movie => "movies",
        LibraryKind::Show => "tvshows",
        LibraryKind::Music => "music",
        LibraryKind::Photo => "photos",
        LibraryKind::HomeVideo => "homevideos",
        // Jellyfin apps play an audiobook's parts like an album's tracks.
        LibraryKind::Audiobook => "music",
        LibraryKind::Book => "books",
    }
}

/// An image tag: changes when the picture changes, so clients can cache by it.
fn tag(id: i64, hash: Option<&str>) -> String {
    match hash {
        Some(h) if !h.is_empty() => h.chars().take(16).collect(),
        _ => format!("a{id}"),
    }
}

pub fn user_data(it: &JfItem) -> Value {
    let mut data = json!({
        "PlaybackPositionTicks": ticks(it.view_offset_ms),
        "PlayCount": it.view_count,
        "IsFavorite": it.favorite,
        "Played": if is_folder(it.kind) {
            it.child_count > 0 && it.unplayed_count == 0 && matches!(it.kind, MediaKind::Show | MediaKind::Season)
        } else {
            it.view_count > 0
        },
        "Key": it.id.to_string(),
        "ItemId": encode(IdKind::Item, it.id),
    });
    if let Some(at) = it.last_viewed_at.and_then(iso_from_ms) {
        data["LastPlayedDate"] = json!(at);
    }
    if let Some(duration) = it.duration_ms.filter(|d| *d > 0)
        && it.view_offset_ms > 0
    {
        let pct = (it.view_offset_ms as f64 / duration as f64 * 100.0).clamp(0.0, 100.0);
        data["PlayedPercentage"] = json!(pct);
    }
    if matches!(it.kind, MediaKind::Show | MediaKind::Season) {
        data["UnplayedItemCount"] = json!(it.unplayed_count);
    }
    data
}

pub fn item(server_id: &str, it: &JfItem) -> Value {
    let id = encode(IdKind::Item, it.id);
    let mut v = json!({
        "Name": it.title,
        "SortName": it.sort_title,
        "ServerId": server_id,
        "Id": id,
        "Etag": tag(it.id, it.primary_hash.as_deref()),
        "Type": type_name(it.kind),
        "MediaType": media_type(it.kind),
        "IsFolder": is_folder(it.kind),
        "LocationType": "FileSystem",
        "DateCreated": iso_from_ms(it.added_at),
        "UserData": user_data(it),
        "ChildCount": it.child_count,
        "ImageTags": {},
        "BackdropImageTags": [],
        "ImageBlurHashes": {},
        "ProviderIds": {},
        "Genres": [],
        "Tags": [],
        "People": [],
        "Studios": [],
        "GenreItems": [],
        "RemoteTrailers": [],
        "LockedFields": [],
        "LockData": false,
    });
    let set = |v: &mut Value, k: &str, x: Value| {
        if !x.is_null() {
            v[k] = x;
        }
    };
    set(&mut v, "OriginalTitle", json!(it.original_title));
    set(&mut v, "Overview", json!(it.summary));
    if let Some(tagline) = &it.tagline {
        v["Taglines"] = json!([tagline]);
    }
    set(&mut v, "OfficialRating", json!(it.content_rating));
    set(&mut v, "CommunityRating", json!(it.rating));
    set(&mut v, "ProductionYear", json!(it.year));
    set(&mut v, "PremiereDate", json!(it.air_date.as_deref().and_then(iso_date)));
    if let Some(ms) = it.duration_ms.filter(|d| *d > 0) {
        v["RunTimeTicks"] = json!(ticks(ms));
    }
    set(&mut v, "IndexNumber", json!(it.idx));
    if let Some(library) = Some(it.library_id) {
        v["ParentId"] = json!(match it.parent_id {
            Some(p) => encode(IdKind::Item, p),
            None => encode(IdKind::Library, library),
        });
    }
    if let Some(status) = &it.status {
        v["Status"] = json!(match status.as_str() {
            "Ended" | "Canceled" | "Cancelled" => "Ended",
            _ => "Continuing",
        });
    }
    let mut providers = serde_json::Map::new();
    if let Some(tmdb) = it.tmdb_id {
        providers.insert("Tmdb".into(), json!(tmdb.to_string()));
    }
    if let Some(imdb) = &it.imdb_id {
        providers.insert("Imdb".into(), json!(imdb));
    }
    v["ProviderIds"] = Value::Object(providers);

    // Pictures: the image route serves an item's own or inherited picture by type.
    let mut tags = serde_json::Map::new();
    if let Some(p) = it.primary_id {
        tags.insert("Primary".into(), json!(tag(p, it.primary_hash.as_deref())));
        if it.primary_owner.is_some_and(|o| o == it.id) || it.kind == MediaKind::Episode {
            v["PrimaryImageAspectRatio"] = json!(match it.kind {
                MediaKind::Episode => 16.0 / 9.0,
                MediaKind::Album | MediaKind::Artist | MediaKind::Track => 1.0,
                _ => 2.0 / 3.0,
            });
        }
    }
    if let Some(t) = it.thumb_id {
        tags.insert("Thumb".into(), json!(tag(t, None)));
    }
    if let Some(l) = it.logo_id {
        tags.insert("Logo".into(), json!(tag(l, None)));
    }
    if let Some(b) = it.banner_id {
        tags.insert("Banner".into(), json!(tag(b, None)));
    }
    v["ImageTags"] = Value::Object(tags);
    if let Some(b) = it.backdrop_id {
        v["BackdropImageTags"] = json!([tag(b, None)]);
    }

    match it.kind {
        MediaKind::Season => {
            if let Some(show) = it.parent_id {
                v["SeriesId"] = json!(encode(IdKind::Item, show));
                v["SeriesName"] = json!(it.parent_title);
            }
        }
        MediaKind::Episode => {
            if let Some(season) = it.parent_id {
                v["SeasonId"] = json!(encode(IdKind::Item, season));
                v["SeasonName"] = json!(it.parent_title);
            }
            if let Some(show) = it.grandparent_id {
                v["SeriesId"] = json!(encode(IdKind::Item, show));
                v["SeriesName"] = json!(it.grandparent_title);
            }
            set(&mut v, "ParentIndexNumber", json!(it.parent_idx));
        }
        MediaKind::Album => {
            if let (Some(artist), Some(name)) = (it.parent_id, &it.parent_title) {
                let pair = json!([{ "Name": name, "Id": encode(IdKind::Item, artist) }]);
                v["AlbumArtist"] = json!(name);
                v["AlbumArtists"] = pair.clone();
                v["ArtistItems"] = pair;
                v["Artists"] = json!([name]);
            }
        }
        MediaKind::Track => {
            if let Some(album) = it.parent_id {
                v["AlbumId"] = json!(encode(IdKind::Item, album));
                v["Album"] = json!(it.parent_title);
                v["AlbumPrimaryImageTag"] =
                    json!(it.primary_id.map(|p| tag(p, it.primary_hash.as_deref())));
            }
            if let (Some(artist), Some(name)) = (it.grandparent_id, &it.grandparent_title) {
                let pair = json!([{ "Name": name, "Id": encode(IdKind::Item, artist) }]);
                v["AlbumArtist"] = json!(name);
                v["AlbumArtists"] = pair.clone();
                v["ArtistItems"] = pair;
                v["Artists"] = json!([name]);
            }
            set(&mut v, "ParentIndexNumber", json!(it.parent_idx));
        }
        MediaKind::Show | MediaKind::Artist => {
            v["RecursiveItemCount"] = json!(it.child_count);
        }
        _ => {}
    }
    if matches!(it.kind, MediaKind::Movie | MediaKind::Episode | MediaKind::Extra) {
        v["VideoType"] = json!("VideoFile");
    }
    v
}

pub fn library_view(server_id: &str, lib: &Library) -> Value {
    let id = encode(IdKind::Library, lib.id.0);
    json!({
        "Name": lib.name,
        "ServerId": server_id,
        "Id": id,
        "Etag": id,
        "DateCreated": iso_from_ms(lib.created_at),
        "Type": "CollectionFolder",
        "IsFolder": true,
        "CollectionType": collection_type(lib.kind),
        "MediaType": "Unknown",
        "LocationType": "FileSystem",
        "ImageTags": {},
        "BackdropImageTags": [],
        "ImageBlurHashes": {},
        "UserData": {
            "PlaybackPositionTicks": 0,
            "PlayCount": 0,
            "IsFavorite": false,
            "Played": false,
            "Key": id,
            "ItemId": id
        },
        "ChildCount": 0,
        "PrimaryImageAspectRatio": 16.0 / 9.0
    })
}

pub fn result(items: Vec<Value>, total: i64, start: u32) -> Value {
    json!({ "Items": items, "TotalRecordCount": total, "StartIndex": start })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_types() {
        assert_eq!(iso_date("2024-05-01").as_deref(), Some("2024-05-01T00:00:00.0000000Z"));
        assert_eq!(iso_date("2024"), None);
        assert_eq!(iso_date("not-a-date"), None);
        assert_eq!(iso_from_ms(0).as_deref(), Some("1970-01-01T00:00:00Z"));
        assert_eq!(kinds_for("Series"), &[MediaKind::Show]);
        assert_eq!(kinds_for("Folder"), &[] as &[MediaKind]);
        assert_eq!(type_name(MediaKind::Track), "Audio");
    }
}
