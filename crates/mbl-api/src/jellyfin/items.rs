//! Browsing for Jellyfin clients: views, `/Items` with filters, details, resume, latest,
//! next up, seasons and episodes, search hints, genres, people, favourites and played state.

use std::collections::HashSet;

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::{Error, ItemId, LibraryId, MediaKind};
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::jellyfin::{self as repo, JfItem, JfQuery, JfSort, Scope};
use serde_json::{Value, json};

use super::Params;
use super::auth::JfUser;
use super::dto::{self, kinds_for, type_name};
use super::ids::{IdKind, decode, encode, expect, ticks};
use crate::{ApiError, AppState};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/userviews", get(views))
        .route("/users/{uid}/views", get(views_for))
        .route("/items", get(items))
        .route("/users/{uid}/items", get(items_for))
        .route("/items/resume", get(resume))
        .route("/useritems/resume", get(resume))
        .route("/users/{uid}/items/resume", get(resume_for))
        .route("/items/latest", get(latest))
        .route("/users/{uid}/items/latest", get(latest_for))
        .route("/items/filters", get(filters))
        .route("/items/filters2", get(filters2))
        .route("/items/{id}", get(item))
        .route("/users/{uid}/items/{id}", get(item_for))
        .route("/items/{id}/similar", get(similar))
        .route("/items/{id}/intros", get(empty_result))
        .route("/users/{uid}/items/{id}/intros", get(empty_result_for))
        .route("/items/{id}/specialfeatures", get(empty_list))
        .route("/users/{uid}/items/{id}/specialfeatures", get(empty_list_for))
        .route("/items/{id}/localtrailers", get(empty_list))
        .route("/users/{uid}/items/{id}/localtrailers", get(empty_list_for))
        .route("/items/{id}/thememedia", get(theme_media))
        .route("/shows/nextup", get(next_up))
        .route("/shows/{id}/seasons", get(seasons))
        .route("/shows/{id}/episodes", get(episodes))
        .route("/search/hints", get(search_hints))
        .route("/genres", get(genres))
        .route("/musicgenres", get(genres))
        .route("/persons", get(persons))
        .route("/persons/{name}", get(person_by_name))
        .route("/userfavoriteitems/{id}", post(favorite).delete(unfavorite))
        .route("/users/{uid}/favoriteitems/{id}", post(favorite_for).delete(unfavorite_for))
        .route("/userplayeditems/{id}", post(played).delete(unplayed))
        .route("/users/{uid}/playeditems/{id}", post(played_for).delete(unplayed_for))
}

fn server_id(state: &AppState) -> &str {
    &state.info.server_id
}

// --- Views ---

async fn views(State(state): State<AppState>, auth: JfUser) -> Result<Json<Value>, ApiError> {
    let libs = state.services.libraries.list(&auth.actor).await?;
    let mut items: Vec<Value> =
        libs.iter().map(|l| dto::library_view(server_id(&state), l)).collect();
    items.extend(super::lists::views(&state, &auth).await?);
    let total = i64::try_from(items.len()).unwrap_or(0);
    Ok(Json(dto::result(items, total, 0)))
}

async fn views_for(
    state: State<AppState>,
    auth: JfUser,
    Path(_uid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    views(state, auth).await
}

// --- /Items ---

fn sort_of(params: &Params, default: &[(JfSort, bool)]) -> Vec<(JfSort, bool)> {
    let fields = params.list("sortby");
    let orders = params.list("sortorder");
    let mut out = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let descending = orders
            .get(i)
            .or_else(|| orders.last())
            .is_some_and(|o| o.eq_ignore_ascii_case("descending"));
        let sort = match field.to_ascii_lowercase().as_str() {
            "sortname" | "name" | "seriessortname" | "album" | "albumartist" | "artist" => {
                JfSort::Name
            }
            "datecreated" | "datelastcontentadded" => JfSort::Added,
            "premieredate" => JfSort::Premiere,
            "productionyear" => JfSort::Year,
            "communityrating" | "criticrating" => JfSort::Rating,
            "runtime" => JfSort::Runtime,
            "dateplayed" | "datelastsaved" => JfSort::Played,
            "playcount" => JfSort::PlayCount,
            "random" => JfSort::Random,
            "indexnumber" | "parentindexnumber" | "airedepisodeorder" => JfSort::Index,
            _ => continue,
        };
        if !out.iter().any(|(s, _)| *s == sort) {
            out.push((sort, descending));
        }
    }
    if out.is_empty() { default.to_vec() } else { out }
}

fn kinds(params: &Params, key: &str) -> Vec<MediaKind> {
    params.list(key).iter().flat_map(|t| kinds_for(t).iter().copied()).collect()
}

async fn genre_names(state: &AppState, ids: &[String]) -> Result<Vec<String>, ApiError> {
    let mut names = Vec::new();
    for id in ids {
        if let Some((IdKind::Genre, g)) = decode(id) {
            let name: Option<String> =
                sqlx::query_scalar("SELECT name FROM tags WHERE id = ? AND kind = 'genre'")
                    .bind(g)
                    .fetch_optional(&state.db.read)
                    .await
                    .map_err(Error::internal)?;
            names.extend(name);
        }
    }
    Ok(names)
}

/// Jellyfin's `GET /Items` query as MBL's.
pub(super) async fn query_of(state: &AppState, params: &Params) -> Result<JfQuery, ApiError> {
    // Music clients ask for an artist's or album's titles by these instead of ParentId.
    let music_parent = ["albumids", "artistids", "albumartistids", "contributingartistids"]
        .iter()
        .find_map(|k| params.list(k).into_iter().next());
    let scope = match params.get("parentid").map(str::to_owned).or(music_parent.clone()) {
        None => None,
        Some(id) => Some(match decode(&id) {
            Some((IdKind::Library, l)) => Scope::Library(LibraryId(l)),
            Some((IdKind::Item, i)) => Scope::Item(ItemId(i)),
            _ => return Err(Error::NotFound.into()),
        }),
    };
    let flags: Vec<String> =
        params.list("filters").iter().map(|f| f.to_ascii_lowercase()).collect();
    let has = |f: &str| flags.iter().any(|x| x == f);
    let mut played = params.bool("isplayed");
    if has("isplayed") {
        played = Some(true);
    }
    if has("isunplayed") {
        played = Some(false);
    }
    let mut favorite = params.bool("isfavorite");
    if has("isfavorite") {
        favorite = Some(true);
    }
    let mut kinds_in = kinds(params, "includeitemtypes");
    if !params.list("includeitemtypes").is_empty() && kinds_in.is_empty() {
        // Only types MBL does not have (e.g. Folder, LiveTvChannel): nothing matches.
        kinds_in.push(MediaKind::Extra);
    }
    let mut exclude = kinds(params, "excludeitemtypes");
    if has("isfolder") {
        kinds_in.retain(|k| {
            matches!(k, MediaKind::Show | MediaKind::Season | MediaKind::Artist | MediaKind::Album)
        });
    }
    if has("isnotfolder") {
        exclude.extend([MediaKind::Show, MediaKind::Season, MediaKind::Artist, MediaKind::Album]);
    }
    let mut genres = params.list("genres");
    genres.extend(genre_names(state, &params.list("genreids")).await?);
    let ids: Vec<ItemId> = params
        .list("ids")
        .iter()
        .filter_map(|id| match decode(id) {
            Some((IdKind::Item, i)) => Some(ItemId(i)),
            _ => None,
        })
        .collect();
    let person = params.list("personids").first().and_then(|p| match decode(p) {
        Some((IdKind::Person, id)) => Some(id),
        _ => None,
    });
    let default_sort: &[(JfSort, bool)] = match scope {
        Some(Scope::Item(_)) => &[(JfSort::Index, false)],
        _ => &[(JfSort::Name, false)],
    };
    Ok(JfQuery {
        scope,
        recursive: params.bool("recursive").unwrap_or(false)
            || (params.get("parentid").is_none() && music_parent.is_some()),
        kinds: kinds_in,
        exclude_kinds: exclude,
        ids,
        search: params.get("searchterm").map(str::to_owned),
        played,
        resumable: has("isresumable"),
        favorite,
        genres,
        years: params.list("years").iter().filter_map(|y| y.parse().ok()).collect(),
        person,
        name_starts_with: params.get("namestartswith").map(str::to_owned),
        sort: sort_of(params, default_sort),
        start: params.int("startindex").and_then(|s| u32::try_from(s).ok()).unwrap_or(0),
        limit: params.int("limit").and_then(|l| u32::try_from(l).ok()),
    })
}

async fn items(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    if let Some(parent) = params.get("parentid")
        && let Some(page) = super::lists::children(&state, &auth, parent, &params).await?
    {
        return Ok(Json(page));
    }
    let types: Vec<String> =
        params.list("includeitemtypes").iter().map(|t| t.to_ascii_lowercase()).collect();
    if !types.is_empty() && types.iter().all(|t| t == "boxset" || t == "playlist") {
        let mut all = Vec::new();
        if types.iter().any(|t| t == "boxset") {
            all.extend(super::lists::collections(&state, &auth).await?);
        }
        if types.iter().any(|t| t == "playlist") {
            all.extend(super::lists::playlists(&state, &auth).await?);
        }
        let total = i64::try_from(all.len()).unwrap_or(0);
        return Ok(Json(dto::result(all, total, 0)));
    }
    let q = query_of(&state, &params).await?;
    // No parent, no search and nothing else: the user's root, i.e. the libraries.
    if q.scope.is_none()
        && !q.recursive
        && q.ids.is_empty()
        && q.search.is_none()
        && q.kinds.is_empty()
        && q.person.is_none()
    {
        return views(State(state), auth).await;
    }
    let filter = ItemFilter::for_user(&auth.actor);
    if let Some(Scope::Library(l)) = q.scope
        && !filter.allows(l)
    {
        return Err(Error::NotFound.into());
    }
    let (rows, total) = repo::query(&state.db, &filter, &q).await?;
    let items = rows.iter().map(|r| dto::item(server_id(&state), r)).collect();
    Ok(Json(dto::result(items, total, q.start)))
}

async fn items_for(
    state: State<AppState>,
    auth: JfUser,
    Path(_uid): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    items(state, auth, params).await
}

// --- One item ---

fn person_type(role: &str) -> &'static str {
    match role {
        "director" => "Director",
        "writer" | "screenplay" | "teleplay" => "Writer",
        "producer" => "Producer",
        "composer" => "Composer",
        "guest" | "guest_star" => "GuestStar",
        _ => "Actor",
    }
}

async fn one(state: &AppState, auth: &JfUser, id: i64) -> Result<JfItem, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    repo::by_ids(&state.db, &filter, &[ItemId(id)])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| Error::NotFound.into())
}

async fn item(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if let Some(v) = super::lists::detail(&state, &auth, &id).await? {
        return Ok(Json(v));
    }
    match decode(&id) {
        Some((IdKind::Library, l)) => {
            let lib = state.services.libraries.get(&auth.actor, LibraryId(l)).await?;
            Ok(Json(dto::library_view(server_id(&state), &lib)))
        }
        Some((IdKind::Item, i)) => {
            let row = one(&state, &auth, i).await?;
            let detail = state.services.items.get(&auth.actor, ItemId(i)).await?;
            let mut v = dto::item(server_id(&state), &row);
            v["Genres"] = json!(detail.genres);
            v["GenreItems"] =
                Value::Array(detail.genres.iter().map(|g| json!({ "Name": g })).collect());
            v["Tags"] = json!(detail.tags);
            v["Studios"] =
                Value::Array(detail.studios.iter().map(|s| json!({ "Name": s })).collect());
            v["ProductionLocations"] = json!(detail.countries);
            v["People"] = Value::Array(
                detail
                    .people
                    .iter()
                    .map(|p| {
                        let mut person = json!({
                            "Name": p.name,
                            "Id": encode(IdKind::Person, p.id),
                            "Type": person_type(&p.role),
                        });
                        if let Some(character) = &p.character {
                            person["Role"] = json!(character);
                        }
                        if p.photo {
                            person["PrimaryImageTag"] = json!(format!("p{}", p.id));
                        }
                        person
                    })
                    .collect(),
            );
            if let Some(trailer) = &detail.trailer_url {
                v["RemoteTrailers"] = json!([{ "Url": trailer, "Name": "Trailer" }]);
            }
            Ok(Json(v))
        }
        _ => Err(Error::NotFound.into()),
    }
}

async fn item_for(
    state: State<AppState>,
    auth: JfUser,
    Path((_uid, id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    item(state, auth, Path(id)).await
}

async fn similar(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let id = expect(&id, IdKind::Item)?;
    let row = one(&state, &auth, id).await?;
    let detail = state.services.items.get(&auth.actor, ItemId(id)).await?;
    let filter = ItemFilter::for_user(&auth.actor);
    let limit = params.int("limit").and_then(|l| u32::try_from(l).ok()).unwrap_or(12).min(50);
    let mut found = Vec::new();
    for genre in detail.genres.iter().take(3) {
        let q = JfQuery {
            scope: Some(Scope::Library(LibraryId(row.library_id))),
            recursive: true,
            kinds: vec![row.kind],
            genres: vec![genre.clone()],
            sort: vec![(JfSort::Random, false)],
            limit: Some(limit),
            ..JfQuery::default()
        };
        let (rows, _) = repo::query(&state.db, &filter, &q).await?;
        for r in rows {
            if r.id != id && !found.iter().any(|f: &JfItem| f.id == r.id) {
                found.push(r);
            }
        }
    }
    found.truncate(limit as usize);
    let total = i64::try_from(found.len()).unwrap_or(0);
    let items = found.iter().map(|r| dto::item(server_id(&state), r)).collect();
    Ok(Json(dto::result(items, total, 0)))
}

async fn empty_result(_auth: JfUser) -> Json<Value> {
    Json(dto::result(Vec::new(), 0, 0))
}

async fn empty_result_for(auth: JfUser, Path(_ids): Path<(String, String)>) -> Json<Value> {
    empty_result(auth).await
}

async fn empty_list(_auth: JfUser) -> Json<Value> {
    Json(json!([]))
}

async fn empty_list_for(auth: JfUser, Path(_ids): Path<(String, String)>) -> Json<Value> {
    empty_list(auth).await
}

async fn theme_media(_auth: JfUser) -> Json<Value> {
    let empty = json!({ "Items": [], "TotalRecordCount": 0, "StartIndex": 0, "OwnerId": "" });
    Json(json!({
        "ThemeVideosResult": empty,
        "ThemeSongsResult": empty,
        "SoundtrackSongsResult": empty
    }))
}

// --- Lists on the home screen ---

fn library_param(params: &Params) -> Option<LibraryId> {
    match params.get("parentid").and_then(decode) {
        Some((IdKind::Library, l)) => Some(LibraryId(l)),
        _ => None,
    }
}

fn limit(params: &Params, default: u32) -> u32 {
    params.int("limit").and_then(|l| u32::try_from(l).ok()).unwrap_or(default).min(repo::MAX_PAGE)
}

async fn resume(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let mut want = kinds(&params, "includeitemtypes");
    if want.is_empty() {
        match params.get("mediatypes").map(str::to_ascii_lowercase).as_deref() {
            Some("audio") => want.push(MediaKind::Track),
            _ => want.extend([MediaKind::Movie, MediaKind::Episode]),
        }
    }
    let rows =
        repo::resume(&state.db, &filter, library_param(&params), &want, limit(&params, 20)).await?;
    let total = i64::try_from(rows.len()).unwrap_or(0);
    let items = rows.iter().map(|r| dto::item(server_id(&state), r)).collect();
    Ok(Json(dto::result(items, total, 0)))
}

async fn resume_for(
    state: State<AppState>,
    auth: JfUser,
    Path(_uid): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    resume(state, auth, params).await
}

async fn latest(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let want = kinds(&params, "includeitemtypes");
    let limit = limit(&params, 20);
    let group = params.bool("groupitems").unwrap_or(true);
    let rows = repo::latest(
        &state.db,
        &filter,
        library_param(&params),
        &want,
        params.bool("isplayed"),
        if group { limit * 4 } else { limit },
    )
    .await?;
    let rows = if group {
        // Episodes stand for their show and tracks for their album, once each.
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for r in &rows {
            let id = match r.kind {
                MediaKind::Episode => r.grandparent_id.unwrap_or(r.id),
                MediaKind::Track => r.parent_id.unwrap_or(r.id),
                _ => r.id,
            };
            if seen.insert(id) {
                ids.push(ItemId(id));
            }
            if ids.len() >= limit as usize {
                break;
            }
        }
        repo::by_ids(&state.db, &filter, &ids).await?
    } else {
        rows
    };
    Ok(Json(Value::Array(rows.iter().map(|r| dto::item(server_id(&state), r)).collect())))
}

async fn latest_for(
    state: State<AppState>,
    auth: JfUser,
    Path(_uid): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    latest(state, auth, params).await
}

async fn next_up(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let show = match params.get("seriesid").and_then(decode) {
        Some((IdKind::Item, i)) => Some(ItemId(i)),
        _ => None,
    };
    let rows = repo::next_up(&state.db, &filter, show, limit(&params, 20)).await?;
    let rows: Vec<&JfItem> = match library_param(&params) {
        Some(l) => rows.iter().filter(|r| r.library_id == l.0).collect(),
        None => rows.iter().collect(),
    };
    let total = i64::try_from(rows.len()).unwrap_or(0);
    let items = rows.iter().map(|r| dto::item(server_id(&state), r)).collect();
    Ok(Json(dto::result(items, total, 0)))
}

async fn seasons(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let show = expect(&id, IdKind::Item)?;
    let filter = ItemFilter::for_user(&auth.actor);
    let q = JfQuery {
        scope: Some(Scope::Item(ItemId(show))),
        kinds: vec![MediaKind::Season],
        sort: vec![(JfSort::Index, false)],
        ..JfQuery::default()
    };
    let (rows, total) = repo::query(&state.db, &filter, &q).await?;
    let items = rows.iter().map(|r| dto::item(server_id(&state), r)).collect();
    Ok(Json(dto::result(items, total, 0)))
}

async fn episodes(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let show = expect(&id, IdKind::Item)?;
    let filter = ItemFilter::for_user(&auth.actor);
    let season = match params.get("seasonid").and_then(decode) {
        Some((IdKind::Item, s)) => Some(s),
        _ => None,
    };
    let mut q = JfQuery {
        scope: Some(Scope::Item(ItemId(season.unwrap_or(show)))),
        recursive: season.is_none(),
        kinds: vec![MediaKind::Episode],
        sort: vec![(JfSort::Index, false)],
        start: params.int("startindex").and_then(|s| u32::try_from(s).ok()).unwrap_or(0),
        limit: params.int("limit").and_then(|l| u32::try_from(l).ok()),
        ..JfQuery::default()
    };
    if params.list("filters").iter().any(|f| f.eq_ignore_ascii_case("isunplayed"))
        || params.bool("isplayed") == Some(false)
    {
        q.played = Some(false);
    }
    let (mut rows, mut total) = repo::query(&state.db, &filter, &q).await?;
    if season.is_none()
        && let Some(number) = params.int("season")
    {
        rows.retain(|r| r.parent_idx == Some(number));
        total = i64::try_from(rows.len()).unwrap_or(0);
    }
    let items = rows.iter().map(|r| dto::item(server_id(&state), r)).collect();
    Ok(Json(dto::result(items, total, q.start)))
}

// --- Search, genres, people ---

async fn search_hints(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let term = params.get("searchterm").unwrap_or_default().to_owned();
    if term.trim().is_empty() {
        return Ok(Json(json!({ "SearchHints": [], "TotalRecordCount": 0 })));
    }
    let filter = ItemFilter::for_user(&auth.actor);
    let mut want = kinds(&params, "includeitemtypes");
    if want.is_empty() {
        want = vec![
            MediaKind::Movie,
            MediaKind::Show,
            MediaKind::Episode,
            MediaKind::Artist,
            MediaKind::Album,
            MediaKind::Track,
        ];
    }
    let q = JfQuery {
        scope: library_param(&params).map(Scope::Library),
        recursive: true,
        kinds: want,
        search: Some(term),
        sort: vec![(JfSort::Name, false)],
        start: params.int("startindex").and_then(|s| u32::try_from(s).ok()).unwrap_or(0),
        limit: Some(limit(&params, 50)),
        ..JfQuery::default()
    };
    let (rows, total) = repo::query(&state.db, &filter, &q).await?;
    let hints: Vec<Value> = rows
        .iter()
        .map(|r| {
            let full = dto::item(server_id(&state), r);
            let id = encode(IdKind::Item, r.id);
            let mut hint = json!({
                "ItemId": id,
                "Id": id,
                "Name": r.title,
                "Type": type_name(r.kind),
                "MediaType": full["MediaType"],
                "IsFolder": full["IsFolder"],
                "ProductionYear": r.year,
                "IndexNumber": r.idx,
                "ParentIndexNumber": r.parent_idx,
                "PrimaryImageTag": full["ImageTags"]["Primary"],
                "ThumbImageTag": full["ImageTags"]["Thumb"],
                "BackdropImageTag": full["BackdropImageTags"][0],
            });
            if let Some(ms) = r.duration_ms {
                hint["RunTimeTicks"] = json!(ticks(ms));
            }
            if r.kind == MediaKind::Episode {
                hint["Series"] = json!(r.grandparent_title);
            }
            if r.kind == MediaKind::Track {
                hint["Album"] = json!(r.parent_title);
                hint["AlbumArtist"] = json!(r.grandparent_title);
            }
            hint
        })
        .collect();
    Ok(Json(json!({ "SearchHints": hints, "TotalRecordCount": total })))
}

async fn genres(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let rows = repo::genres(
        &state.db,
        &filter,
        library_param(&params),
        &kinds(&params, "includeitemtypes"),
    )
    .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|(id, name, count)| {
            json!({
                "Name": name,
                "ServerId": server_id(&state),
                "Id": encode(IdKind::Genre, *id),
                "Type": "Genre",
                "IsFolder": true,
                "MediaType": "Unknown",
                "ChildCount": count,
                "ImageTags": {},
                "BackdropImageTags": [],
            })
        })
        .collect();
    let total = i64::try_from(items.len()).unwrap_or(0);
    Ok(Json(dto::result(items, total, 0)))
}

fn person_dto(state: &AppState, id: i64, name: &str, photo: bool) -> Value {
    let mut v = json!({
        "Name": name,
        "ServerId": server_id(state),
        "Id": encode(IdKind::Person, id),
        "Type": "Person",
        "IsFolder": false,
        "MediaType": "Unknown",
        "ImageTags": {},
        "BackdropImageTags": [],
    });
    if photo {
        v["ImageTags"] = json!({ "Primary": format!("p{id}") });
    }
    v
}

async fn persons(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let rows =
        repo::people(&state.db, &filter, params.get("searchterm"), limit(&params, 100)).await?;
    let items: Vec<Value> =
        rows.iter().map(|(id, name, photo)| person_dto(&state, *id, name, *photo)).collect();
    let total = i64::try_from(items.len()).unwrap_or(0);
    Ok(Json(dto::result(items, total, 0)))
}

async fn person_by_name(
    State(state): State<AppState>,
    auth: JfUser,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    // Paths are lowercased; names match without regard to case.
    let found = repo::people(&state.db, &filter, Some(&name), 20).await?;
    let (id, name, photo) =
        found.into_iter().find(|(_, n, _)| n.eq_ignore_ascii_case(&name)).ok_or(Error::NotFound)?;
    Ok(Json(person_dto(&state, id, &name, photo)))
}

// --- Favourites and played state ---

async fn user_data_of(state: &AppState, auth: &JfUser, id: i64) -> Result<Json<Value>, ApiError> {
    Ok(Json(dto::user_data(&one(state, auth, id).await?)))
}

async fn set_favorite(
    state: &AppState,
    auth: &JfUser,
    id: &str,
    on: bool,
) -> Result<Json<Value>, ApiError> {
    let id = expect(id, IdKind::Item)?;
    one(state, auth, id).await?;
    repo::set_favorite(&state.db, auth.actor.user_id.0, ItemId(id), on).await?;
    user_data_of(state, auth, id).await
}

async fn favorite(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    set_favorite(&state, &auth, &id, true).await
}

async fn unfavorite(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    set_favorite(&state, &auth, &id, false).await
}

async fn favorite_for(
    State(state): State<AppState>,
    auth: JfUser,
    Path((_uid, id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    set_favorite(&state, &auth, &id, true).await
}

async fn unfavorite_for(
    State(state): State<AppState>,
    auth: JfUser,
    Path((_uid, id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    set_favorite(&state, &auth, &id, false).await
}

async fn set_played(
    state: &AppState,
    auth: &JfUser,
    id: &str,
    on: bool,
) -> Result<Json<Value>, ApiError> {
    let id = expect(id, IdKind::Item)?;
    if on {
        state.services.watch.mark_watched(&auth.actor, ItemId(id)).await?;
    } else {
        state.services.watch.mark_unwatched(&auth.actor, ItemId(id)).await?;
    }
    user_data_of(state, auth, id).await
}

async fn played(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    set_played(&state, &auth, &id, true).await
}

async fn unplayed(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    set_played(&state, &auth, &id, false).await
}

async fn played_for(
    State(state): State<AppState>,
    auth: JfUser,
    Path((_uid, id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    set_played(&state, &auth, &id, true).await
}

async fn unplayed_for(
    State(state): State<AppState>,
    auth: JfUser,
    Path((_uid, id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    set_played(&state, &auth, &id, false).await
}

// --- Filters ---

async fn filters(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let genres = repo::genres(
        &state.db,
        &filter,
        library_param(&params),
        &kinds(&params, "includeitemtypes"),
    )
    .await?;
    Ok(Json(json!({
        "Genres": genres.iter().map(|(_, n, _)| n).collect::<Vec<_>>(),
        "Tags": [],
        "OfficialRatings": [],
        "Years": []
    })))
}

async fn filters2(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let genres = repo::genres(
        &state.db,
        &filter,
        library_param(&params),
        &kinds(&params, "includeitemtypes"),
    )
    .await?;
    Ok(Json(json!({
        "Genres": genres
            .iter()
            .map(|(id, n, _)| json!({ "Name": n, "Id": encode(IdKind::Genre, *id) }))
            .collect::<Vec<_>>(),
        "Tags": []
    })))
}
