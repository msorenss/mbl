//! Sign-in for Jellyfin clients: tokens from Jellyfin's headers, `AuthenticateByName`,
//! Quick Connect and the signed-in user. Tokens are ordinary MBL sessions.

use axum::extract::{FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::{Error, LibraryAccess};
use mbl_service::{Authenticated, DeviceInfo, QuickConnectInitRequest};
use serde_json::{Value, json};

use super::ids::{IdKind, encode, expect};
use super::{Params, field};
use crate::extract::{ClientNetwork, client_ip};
use crate::{ApiError, AppState};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/users/authenticatebyname", post(authenticate_by_name))
        .route("/users/authenticatewithquickconnect", post(authenticate_with_quick_connect))
        .route("/users/public", get(public_users))
        .route("/users/me", get(me))
        .route("/users", get(users))
        .route("/users/{id}", get(user))
        .route("/quickconnect/enabled", get(quick_connect_enabled))
        .route("/quickconnect/initiate", get(quick_connect_initiate).post(quick_connect_initiate))
        .route("/quickconnect/connect", get(quick_connect_connect))
        .route("/sessions/logout", post(logout))
        .route("/sessions/capabilities", post(no_content))
        .route("/sessions/capabilities/full", post(no_content))
}

/// What a Jellyfin client says about itself in `Authorization: MediaBrowser …`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientInfo {
    pub client: Option<String>,
    pub device: Option<String>,
    pub device_id: Option<String>,
    pub version: Option<String>,
    pub token: Option<String>,
}

/// Parse `MediaBrowser Client="…", Device="…", DeviceId="…", Version="…", Token="…"`.
pub fn parse_authorization(value: &str) -> Option<ClientInfo> {
    let rest = value.trim();
    let (scheme, rest) = rest.split_once(char::is_whitespace)?;
    if !scheme.eq_ignore_ascii_case("mediabrowser") && !scheme.eq_ignore_ascii_case("emby") {
        return None;
    }
    let mut info = ClientInfo::default();
    for part in rest.split(',') {
        let Some((key, value)) = part.split_once('=') else { continue };
        let value = value.trim().trim_matches('"');
        let value = percent_decode(value);
        if value.is_empty() {
            continue;
        }
        match key.trim().to_ascii_lowercase().as_str() {
            "client" => info.client = Some(value),
            "device" => info.device = Some(value),
            "deviceid" => info.device_id = Some(value),
            "version" => info.version = Some(value),
            "token" => info.token = Some(value),
            _ => {}
        }
    }
    Some(info)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) =
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn client_info(headers: &HeaderMap) -> ClientInfo {
    for name in ["authorization", "x-emby-authorization"] {
        if let Some(info) =
            headers.get(name).and_then(|v| v.to_str().ok()).and_then(parse_authorization)
        {
            return info;
        }
    }
    ClientInfo::default()
}

/// The token from Jellyfin's headers or query (`api_key`, `ApiKey`).
fn token(parts: &Parts) -> Option<String> {
    if let Some(token) = client_info(&parts.headers).token {
        return Some(token);
    }
    for name in ["x-emby-token", "x-mediabrowser-token"] {
        if let Some(v) = parts.headers.get(name).and_then(|v| v.to_str().ok())
            && !v.trim().is_empty()
        {
            return Some(v.trim().to_owned());
        }
    }
    if let Some(v) = parts.headers.get("authorization").and_then(|v| v.to_str().ok())
        && let Some(t) = v.strip_prefix("Bearer ")
    {
        return Some(t.trim().to_owned());
    }
    let params = Params::from_query(parts.uri.query());
    params.get("api_key").or_else(|| params.get("apikey")).map(str::to_owned)
}

/// A signed-in Jellyfin client.
#[derive(Debug, Clone)]
pub struct JfUser(pub Authenticated);

impl std::ops::Deref for JfUser {
    type Target = Authenticated;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl FromRequestParts<AppState> for JfUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = token(parts).ok_or(Error::Unauthorized)?;
        Ok(Self(state.services.auth.authenticate(&token).await?))
    }
}

fn device(headers: &HeaderMap) -> DeviceInfo {
    let info = client_info(headers);
    DeviceInfo { device_name: info.device, client_name: info.client }
}

pub(super) fn user_dto(
    state: &AppState,
    id: i64,
    name: &str,
    admin: bool,
    access: &LibraryAccess,
) -> Value {
    let all = matches!(access, LibraryAccess::All);
    let folders: Vec<String> = match access {
        LibraryAccess::All => Vec::new(),
        LibraryAccess::Only(ids) => ids.iter().map(|l| encode(IdKind::Library, l.0)).collect(),
    };
    json!({
        "Name": name,
        "ServerId": state.info.server_id,
        "Id": encode(IdKind::User, id),
        "HasPassword": true,
        "HasConfiguredPassword": true,
        "HasConfiguredEasyPassword": false,
        "EnableAutoLogin": false,
        "Configuration": {
            "AudioLanguagePreference": "",
            "PlayDefaultAudioTrack": true,
            "SubtitleLanguagePreference": "",
            "DisplayMissingEpisodes": false,
            "GroupedFolders": [],
            "SubtitleMode": "Default",
            "DisplayCollectionsView": false,
            "EnableLocalPassword": false,
            "OrderedViews": [],
            "LatestItemsExcludes": [],
            "MyMediaExcludes": [],
            "HidePlayedInLatest": true,
            "RememberAudioSelections": true,
            "RememberSubtitleSelections": true,
            "EnableNextEpisodeAutoPlay": true,
            "CastReceiverId": null
        },
        "Policy": {
            "IsAdministrator": admin,
            "IsHidden": false,
            "EnableCollectionManagement": false,
            "EnableSubtitleManagement": false,
            "EnableLyricManagement": false,
            "IsDisabled": false,
            "BlockedTags": [],
            "AllowedTags": [],
            "EnableUserPreferenceAccess": true,
            "AccessSchedules": [],
            "BlockUnratedItems": [],
            "EnableRemoteControlOfOtherUsers": false,
            "EnableSharedDeviceControl": false,
            "EnableRemoteAccess": true,
            "EnableLiveTvManagement": false,
            "EnableLiveTvAccess": false,
            "EnableMediaPlayback": true,
            "EnableAudioPlaybackTranscoding": true,
            "EnableVideoPlaybackTranscoding": true,
            "EnablePlaybackRemuxing": true,
            "ForceRemoteSourceTranscoding": false,
            "EnableContentDeletion": false,
            "EnableContentDeletionFromFolders": [],
            "EnableContentDownloading": true,
            "EnableSyncTranscoding": false,
            "EnableMediaConversion": false,
            "EnabledDevices": [],
            "EnableAllDevices": true,
            "EnabledChannels": [],
            "EnableAllChannels": false,
            "EnabledFolders": folders,
            "EnableAllFolders": all,
            "InvalidLoginAttemptCount": 0,
            "LoginAttemptsBeforeLockout": -1,
            "MaxActiveSessions": 0,
            "EnablePublicSharing": false,
            "BlockedMediaFolders": [],
            "BlockedChannels": [],
            "RemoteClientBitrateLimit": 0,
            "AuthenticationProviderId":
                "Jellyfin.Server.Implementations.Users.DefaultAuthenticationProvider",
            "PasswordResetProviderId":
                "Jellyfin.Server.Implementations.Users.DefaultPasswordResetProvider",
            "SyncPlayAccess": "None"
        }
    })
}

async fn signed_in_dto(state: &AppState, auth: &Authenticated) -> Result<Value, ApiError> {
    let me = state.services.auth.me(&auth.actor).await?;
    Ok(user_dto(state, me.id.0, &me.display_name, auth.actor.is_admin, &auth.actor.library_access))
}

async fn authentication_result(
    state: &AppState,
    headers: &HeaderMap,
    token: String,
) -> Result<Response, ApiError> {
    let auth = state.services.auth.authenticate(&token).await?;
    let user = signed_in_dto(state, &auth).await?;
    let info = client_info(headers);
    let now = now_iso();
    Ok(Json(json!({
        "User": user,
        "SessionInfo": {
            "Id": auth.session_id.0.to_string(),
            "UserId": encode(IdKind::User, auth.actor.user_id.0),
            "UserName": user["Name"],
            "Client": info.client,
            "DeviceName": info.device,
            "DeviceId": info.device_id,
            "ApplicationVersion": info.version,
            "LastActivityDate": now,
            "LastPlaybackCheckIn": now,
            "IsActive": true,
            "SupportsMediaControl": false,
            "SupportsRemoteControl": false,
            "HasCustomDeviceName": false,
            "PlayableMediaTypes": [],
            "SupportedCommands": [],
            "ServerId": state.info.server_id
        },
        "AccessToken": token,
        "ServerId": state.info.server_id
    }))
    .into_response())
}

pub(super) fn now_iso() -> String {
    super::dto::iso_from_ms(mbl_core::time::now_ms()).unwrap_or_default()
}

async fn authenticate_by_name(
    State(state): State<AppState>,
    extensions: Extensions,
    ClientNetwork(net): ClientNetwork,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let username = field(&body, "Username").and_then(Value::as_str).unwrap_or_default().to_owned();
    let password = field(&body, "Pw")
        .or_else(|| field(&body, "Password"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    state.login_limiter.check(&client_ip(&extensions), &username)?;
    let result = state
        .services
        .auth
        .login_explained(&username, &password, None, &device(&headers), net.is_wan())
        .await;
    match result {
        Ok(login) => authentication_result(&state, &headers, login.token).await,
        Err((error, reason)) => {
            // Accounts with two-step sign-in use Quick Connect: Jellyfin has no field for a code.
            tracing::warn!(username = %username, ip = %client_ip(&extensions), reason, "failed Jellyfin sign-in");
            Err(match reason {
                Some(_) => Error::Unauthorized.into(),
                None => error.into(),
            })
        }
    }
}

async fn authenticate_with_quick_connect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let secret = field(&body, "Secret").and_then(Value::as_str).unwrap_or_default();
    let polled = state.services.intelligence.quick_connect_poll(secret).await?;
    let token = polled.token.ok_or(Error::Unauthorized)?;
    authentication_result(&state, &headers, token).await
}

async fn public_users() -> Json<Value> {
    // No account names before sign-in.
    Json(json!([]))
}

async fn me(State(state): State<AppState>, auth: JfUser) -> Result<Json<Value>, ApiError> {
    Ok(Json(signed_in_dto(&state, &auth).await?))
}

async fn users(State(state): State<AppState>, auth: JfUser) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!([signed_in_dto(&state, &auth).await?])))
}

async fn user(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if expect(&id, IdKind::User)? != auth.actor.user_id.0 {
        return Err(Error::NotFound.into());
    }
    Ok(Json(signed_in_dto(&state, &auth).await?))
}

async fn quick_connect_enabled() -> Json<bool> {
    Json(true)
}

fn quick_connect_result(secret: &str, code: &str, authenticated: bool, info: &ClientInfo) -> Value {
    json!({
        "Authenticated": authenticated,
        "Secret": secret,
        "Code": code,
        "DeviceId": info.device_id.clone().unwrap_or_default(),
        "DeviceName": info.device.clone().unwrap_or_default(),
        "AppName": info.client.clone().unwrap_or_default(),
        "AppVersion": info.version.clone().unwrap_or_default(),
        "DateAdded": now_iso()
    })
}

async fn quick_connect_initiate(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let info = client_info(&headers);
    let started = state
        .services
        .intelligence
        .quick_connect_init(QuickConnectInitRequest {
            device_name: info.device.clone(),
            client_name: info.client.clone(),
        })
        .await?;
    Ok(Json(quick_connect_result(&started.secret, &started.code, false, &info)))
}

async fn quick_connect_connect(
    State(state): State<AppState>,
    headers: HeaderMap,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let secret = params.get("secret").ok_or(Error::NotFound)?;
    let approved = state.services.intelligence.quick_connect_approved(secret).await?;
    Ok(Json(quick_connect_result(secret, "", approved, &client_info(&headers))))
}

async fn logout(State(state): State<AppState>, auth: JfUser) -> Result<StatusCode, ApiError> {
    state.services.auth.logout(auth.session_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn no_content(_auth: JfUser) -> StatusCode {
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mediabrowser_header_is_read() {
        let info = parse_authorization(
            r#"MediaBrowser Client="Swiftfin", Device="iPhone%2015", DeviceId="abc", Version="1.2", Token="tok""#,
        )
        .unwrap();
        assert_eq!(info.client.as_deref(), Some("Swiftfin"));
        assert_eq!(info.device.as_deref(), Some("iPhone 15"));
        assert_eq!(info.device_id.as_deref(), Some("abc"));
        assert_eq!(info.token.as_deref(), Some("tok"));
        assert!(parse_authorization("Bearer tok").is_none());
        let empty = parse_authorization(r#"MediaBrowser Client="Findroid", Token="""#).unwrap();
        assert_eq!(empty.token, None);
    }
}
