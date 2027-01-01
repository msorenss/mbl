//! Remote Library Node API endpoints (M8.10, M8.11): pairing, status, catalog delta sync,
//! and LAN direct play handover.

use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbl_core::folders::DirListing;
use mbl_core::{
    Error, FoundNode, ItemId, LibraryId, LibraryKind, NodeCatalogSyncRequest,
    NodeCatalogSyncResponse, NodeHandoverResponse, NodeId, NodePairRequest, NodePairResponse,
    NodeProbeUpload, NodeProbeUploadResponse,
};
use mbl_db::repo::nodes::{RemoteNodeLibraryRow, RemoteNodeRow};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::ApiError;
use crate::extract::{AdminUser, AuthUser, ClientNetwork};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodePairingCodeResponse {
    pub code: String,
    pub expires_in_secs: u32,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddWaitingNode {
    /// `192.168.1.60`, or with another port than 8430: `192.168.1.60:8500`.
    pub address: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShareNodeFolder {
    pub name: String,
    pub kind: LibraryKind,
    /// The folder on the node's computer.
    pub path: String,
    /// Put it in this library, whose kind then counts instead of `kind`. Without it the folder
    /// gets a library of its own.
    #[serde(default)]
    pub library_id: Option<LibraryId>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MoveNodeFolder {
    pub library_id: LibraryId,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NodeTranscoding {
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BrowseNodeQuery {
    path: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/nodes/pairing-code", post(generate_node_pairing_code))
        .route("/api/v1/nodes/pair", post(pair_node))
        .route("/api/v1/nodes", get(list_nodes))
        .route("/api/v1/nodes/{id}", get(get_node).delete(delete_node))
        .route(
            "/api/v1/nodes/{id}/sync-catalog",
            post(sync_catalog).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route(
            "/api/v1/nodes/{id}/catalog/probes",
            post(upload_probes).layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/api/v1/nodes/{id}/libraries", get(list_libraries).post(share_folder))
        .route("/api/v1/nodes/{id}/libraries/{folderId}", put(move_folder).delete(unshare_folder))
        .route("/api/v1/nodes/{id}/browse", get(browse_node))
        .route("/api/v1/nodes/{id}/transcoding", put(set_transcoding))
        .route("/api/v1/nodes/waiting", get(find_waiting).post(add_waiting))
        .route("/api/v1/nodes/{id}/stream/handover/{itemId}", get(smart_handover))
}

#[utoipa::path(
    post,
    path = "/api/v1/nodes/pairing-code",
    responses(
        (status = 200, description = "Pairing code generated", body = NodePairingCodeResponse),
        (status = 403, description = "Forbidden (Admin only)"),
    ),
    security(("bearer_auth" = []))
)]
async fn generate_node_pairing_code(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<NodePairingCodeResponse>, ApiError> {
    let code = state.services.nodes.generate_pairing_code(&auth.actor).await?;
    Ok(Json(NodePairingCodeResponse { code, expires_in_secs: 900 }))
}

#[utoipa::path(
    post,
    path = "/api/v1/nodes/pair",
    request_body = NodePairRequest,
    responses(
        (status = 200, description = "Remote library node paired", body = NodePairResponse),
        (status = 401, description = "Invalid or expired pairing code"),
        (status = 429, description = "Too many pairing attempts"),
    )
)]
async fn pair_node(
    State(state): State<AppState>,
    extensions: axum::http::Extensions,
    Json(req): Json<NodePairRequest>,
) -> Result<Json<NodePairResponse>, ApiError> {
    // Public route: limit guesses per address and in total, like sign-in.
    state.login_limiter.check(&crate::extract::client_ip(&extensions), "\0pairing")?;
    let resp = state.services.nodes.pair_node(req).await?;
    Ok(Json(resp))
}

#[utoipa::path(
    get,
    path = "/api/v1/nodes",
    responses(
        (status = 200, description = "List registered remote storage nodes", body = Vec<RemoteNodeRow>),
        (status = 403, description = "Forbidden (Admin only)"),
    ),
    security(("bearer_auth" = []))
)]
async fn list_nodes(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<RemoteNodeRow>>, ApiError> {
    let nodes = state.services.nodes.list_nodes(&auth.actor).await?;
    Ok(Json(nodes))
}

#[utoipa::path(
    get,
    path = "/api/v1/nodes/{id}",
    params(("id" = i64, Path)),
    responses(
        (status = 200, description = "Remote storage node details", body = RemoteNodeRow),
        (status = 404, description = "Node not found"),
        (status = 403, description = "Forbidden (Admin only)"),
    ),
    security(("bearer_auth" = []))
)]
async fn get_node(
    auth: AuthUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<NodeId>,
) -> Result<Json<RemoteNodeRow>, ApiError> {
    let node = state.services.nodes.get_node(&auth.actor, id).await?;
    Ok(Json(node))
}

#[utoipa::path(
    delete,
    path = "/api/v1/nodes/{id}",
    params(("id" = i64, Path)),
    responses(
        (status = 204, description = "Remote storage node revoked"),
        (status = 404, description = "Node not found"),
        (status = 403, description = "Forbidden (Admin only)"),
    ),
    security(("bearer_auth" = []))
)]
async fn delete_node(
    auth: AuthUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<NodeId>,
) -> Result<StatusCode, ApiError> {
    state.services.nodes.delete_node(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/v1/nodes/{id}/sync-catalog",
    params(("id" = i64, Path)),
    request_body = NodeCatalogSyncRequest,
    responses(
        (status = 200, description = "Catalog synced successfully", body = NodeCatalogSyncResponse),
        (status = 401, description = "Unauthorized node"),
        (status = 404, description = "Node not found"),
    ),
    security(("node_bearer_auth" = []))
)]
async fn sync_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<NodeId>,
    Json(req): Json<NodeCatalogSyncRequest>,
) -> Result<Json<NodeCatalogSyncResponse>, ApiError> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(Error::Unauthorized)?;

    let node = state.services.nodes.authenticate(auth_header).await?;
    if node.id != id {
        return Err(Error::Unauthorized.into());
    }

    let resp = state.services.nodes.sync_catalog(id, req).await?;
    Ok(Json(resp))
}

#[utoipa::path(
    get,
    path = "/api/v1/nodes/{id}/libraries",
    operation_id = "list_node_libraries",
    params(("id" = i64, Path)),
    responses(
        (status = 200, description = "List synced libraries for node", body = Vec<RemoteNodeLibraryRow>),
        (status = 404, description = "Node not found"),
        (status = 403, description = "Forbidden (Admin only)"),
    ),
    security(("bearer_auth" = []))
)]
async fn list_libraries(
    auth: AuthUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<NodeId>,
) -> Result<Json<Vec<RemoteNodeLibraryRow>>, ApiError> {
    let libs = state.services.nodes.list_node_libraries(&auth.actor, id).await?;
    Ok(Json(libs))
}

#[utoipa::path(
    post,
    path = "/api/v1/nodes/{id}/catalog/probes",
    params(("id" = i64, Path)),
    request_body = NodeProbeUpload,
    responses(
        (status = 200, description = "Probe results imported", body = NodeProbeUploadResponse),
        (status = 401, description = "Unauthorized node"),
        (status = 422, description = "Too many files"),
    ),
    security(("node_bearer_auth" = []))
)]
async fn upload_probes(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<NodeId>,
    Json(upload): Json<NodeProbeUpload>,
) -> Result<Json<NodeProbeUploadResponse>, ApiError> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(Error::Unauthorized)?;
    let node = state.services.nodes.authenticate(auth_header).await?;
    if node.id != id {
        return Err(Error::Unauthorized.into());
    }
    Ok(Json(state.services.nodes.upload_probes(id, upload).await?))
}

/// Where a signed-in client should play a node-hosted item from: a signed URL straight to the
/// storage node on the local network, otherwise the server's own (relayed) stream URLs.
#[utoipa::path(
    get,
    path = "/api/v1/nodes/{id}/stream/handover/{itemId}",
    params(
        ("id" = i64, Path),
        ("itemId" = i64, Path)
    ),
    responses(
        (status = 200, description = "Smart handover evaluation", body = NodeHandoverResponse),
        (status = 404, description = "Item has no file on this node, or no access"),
    ),
    security(("bearer_auth" = []))
)]
async fn smart_handover(
    auth: AuthUser,
    ClientNetwork(net): ClientNetwork,
    State(state): State<AppState>,
    AxumPath((id, item_id)): AxumPath<(NodeId, ItemId)>,
) -> Result<Json<NodeHandoverResponse>, ApiError> {
    let resolved = state.services.stream.node_part(&auth.actor, item_id, id).await?;
    let path = resolved.path.to_string_lossy().into_owned();
    Ok(Json(state.services.nodes.handover(&path, net.is_lan()).await?))
}

/// Storage nodes on the local network that wait to be added (takes about two seconds).
#[utoipa::path(
    get,
    path = "/api/v1/nodes/waiting",
    operation_id = "find_waiting_nodes",
    responses((status = 200, body = Vec<FoundNode>), (status = 403)),
    security(("bearer_auth" = []))
)]
async fn find_waiting(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<FoundNode>>, ApiError> {
    Ok(Json(state.services.nodes.find_waiting(&auth.actor).await?))
}

/// Adds a storage node that waits, by its address. No code is needed.
#[utoipa::path(
    post,
    path = "/api/v1/nodes/waiting",
    operation_id = "add_waiting_node",
    request_body = AddWaitingNode,
    responses(
        (status = 200, body = RemoteNodeRow),
        (status = 403),
        (status = 422, description = "The node belongs to a server or no longer waits"),
        (status = 503, description = "The node does not answer"),
    ),
    security(("bearer_auth" = []))
)]
async fn add_waiting(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(req): Json<AddWaitingNode>,
) -> Result<Json<RemoteNodeRow>, ApiError> {
    let port = state.info.listen.port;
    Ok(Json(state.services.nodes.add_waiting(&auth.actor, &req.address, port).await?))
}

/// The folders on a storage node, to choose one to share.
#[utoipa::path(
    get,
    path = "/api/v1/nodes/{id}/browse",
    operation_id = "browse_node_folders",
    params(("id" = i64, Path), ("path" = Option<String>, Query)),
    responses((status = 200, body = DirListing), (status = 403), (status = 503)),
    security(("bearer_auth" = []))
)]
async fn browse_node(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<NodeId>,
    Query(q): Query<BrowseNodeQuery>,
) -> Result<Json<DirListing>, ApiError> {
    Ok(Json(state.services.nodes.browse(&auth.actor, id, q.path).await?))
}

/// Shares a folder on a storage node, in a library of its own or an existing one. Its titles
/// appear within a minute.
#[utoipa::path(
    post,
    path = "/api/v1/nodes/{id}/libraries",
    operation_id = "share_node_folder",
    params(("id" = i64, Path)),
    request_body = ShareNodeFolder,
    responses((status = 204), (status = 403), (status = 422), (status = 503)),
    security(("bearer_auth" = []))
)]
async fn share_folder(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<NodeId>,
    Json(req): Json<ShareNodeFolder>,
) -> Result<StatusCode, ApiError> {
    state
        .services
        .nodes
        .share_folder(&auth.actor, id, req.name, req.kind, req.path, req.library_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Puts a shared folder with its titles into another library of the same kind. The library it
/// had goes, and what was watched stays. Only for a folder that is alone in its library.
#[utoipa::path(
    put,
    path = "/api/v1/nodes/{id}/libraries/{folderId}",
    operation_id = "move_node_folder",
    params(("id" = i64, Path), ("folderId" = i64, Path)),
    request_body = MoveNodeFolder,
    responses((status = 204), (status = 403), (status = 404), (status = 409), (status = 422)),
    security(("bearer_auth" = []))
)]
async fn move_folder(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    AxumPath((id, folder)): AxumPath<(NodeId, i64)>,
    Json(req): Json<MoveNodeFolder>,
) -> Result<StatusCode, ApiError> {
    state.services.nodes.move_folder(&auth.actor, id, folder, req.library_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Stops sharing a folder on a storage node and removes its titles, and its library when nothing
/// else is in it. No files are deleted.
#[utoipa::path(
    delete,
    path = "/api/v1/nodes/{id}/libraries/{folderId}",
    operation_id = "unshare_node_folder",
    params(("id" = i64, Path), ("folderId" = i64, Path)),
    responses((status = 204), (status = 403), (status = 422), (status = 503)),
    security(("bearer_auth" = []))
)]
async fn unshare_folder(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    AxumPath((id, folder)): AxumPath<(NodeId, i64)>,
) -> Result<StatusCode, ApiError> {
    state.services.nodes.unshare_folder(&auth.actor, id, folder).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets a storage node's computer convert video for this server too, or stops that. Turning it
/// on tests the computer's encoders first, which can take a minute.
#[utoipa::path(
    put,
    path = "/api/v1/nodes/{id}/transcoding",
    operation_id = "set_node_transcoding",
    params(("id" = i64, Path)),
    request_body = NodeTranscoding,
    responses((status = 204), (status = 403), (status = 422), (status = 503)),
    security(("bearer_auth" = []))
)]
async fn set_transcoding(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<NodeId>,
    Json(req): Json<NodeTranscoding>,
) -> Result<StatusCode, ApiError> {
    if let Some(earlier) =
        state.services.nodes.set_transcoding(&auth.actor, id, req.enabled).await?
    {
        state.services.workers.delete_worker(&auth.actor, earlier).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
