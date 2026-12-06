//! AI without a Hailo NPU (Ollama, ONNX Runtime, whisper.cpp), set up from the Hardware page
//! (admin).

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mbl_service::ai_engines::{AiEnginesStatus, UpdateAiSettings, VisionModels};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/hw/ai", get(ai_engines).put(update_ai_engines))
        .route("/api/v1/hw/ai/ollama-models", get(ai_ollama_models))
        .route("/api/v1/hw/ai/components/{id}/install", post(install_ai_component))
        .route("/api/v1/hw/ai/components/{id}", delete(remove_ai_component))
        .route("/api/v1/hw/ai/vision-models", get(ai_vision_models))
        .route("/api/v1/hw/ai/vision-models/{name}/pull", post(pull_ai_vision_model))
        .route("/api/v1/hw/ai/vision-models/{name}", delete(remove_ai_vision_model))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct OllamaModelsQuery {
    /// Ollama's address to ask; the saved one when left out.
    pub url: Option<String>,
}

/// Which engine does each AI job (scene sentence, objects, speech), the settings for the
/// engines that stand in for the NPU, and what is installed.
#[utoipa::path(get, path = "/api/v1/hw/ai", operation_id = "ai_engines", tag = "hardware",
    responses((status = 200, body = AiEnginesStatus), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn ai_engines(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<AiEnginesStatus>, ApiError> {
    Ok(Json(state.services.ai_engines.status(&auth.actor).await?))
}

/// Change the Ollama address and vision model, object detection and the speech model size.
#[utoipa::path(put, path = "/api/v1/hw/ai", operation_id = "update_ai_engines", tag = "hardware",
    request_body = UpdateAiSettings,
    responses((status = 200, body = AiEnginesStatus), (status = 403), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn update_ai_engines(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<UpdateAiSettings>,
) -> Result<Json<AiEnginesStatus>, ApiError> {
    Ok(Json(state.services.ai_engines.update(&auth.actor, body).await?))
}

/// The models in Ollama, vision models first.
#[utoipa::path(get, path = "/api/v1/hw/ai/ollama-models", operation_id = "ai_ollama_models", tag = "hardware",
    params(OllamaModelsQuery),
    responses((status = 200, body = Vec<mbl_ai::ollama::OllamaModelInfo>), (status = 403),
        (status = 503, description = "Ollama did not answer")),
    security(("bearer_auth" = [])))]
pub(crate) async fn ai_ollama_models(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<OllamaModelsQuery>,
) -> Result<Json<Vec<mbl_ai::ollama::OllamaModelInfo>>, ApiError> {
    Ok(Json(state.services.ai_engines.ollama_models(&auth.actor, query.url.as_deref()).await?))
}

/// Download and install a component in the background (ONNX Runtime, YOLO, whisper.cpp, a
/// Whisper model).
#[utoipa::path(post, path = "/api/v1/hw/ai/components/{id}/install", operation_id = "install_ai_component", tag = "hardware",
    params(("id" = String, Path, description = "onnx-runtime, yolo, whisper-cpp, whisper-base or whisper-small")),
    responses((status = 202, description = "Installing; follow it in GET /hw/ai"), (status = 403), (status = 404),
        (status = 409, description = "Something else is downloading"),
        (status = 422, description = "Not available on this server, or not enough space")),
    security(("bearer_auth" = [])))]
pub(crate) async fn install_ai_component(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.ai_engines.install(&auth.actor, &id).await?;
    Ok(StatusCode::ACCEPTED)
}

#[utoipa::path(delete, path = "/api/v1/hw/ai/components/{id}", operation_id = "remove_ai_component", tag = "hardware",
    params(("id" = String, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_ai_component(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.ai_engines.remove(&auth.actor, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Vision models MBL can pull into Ollama, with download size, estimated graphics memory and
/// whether each fits this computer's card; installed and loaded models are marked.
#[utoipa::path(get, path = "/api/v1/hw/ai/vision-models", operation_id = "ai_vision_models", tag = "hardware",
    params(OllamaModelsQuery),
    responses((status = 200, body = VisionModels), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn ai_vision_models(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<OllamaModelsQuery>,
) -> Result<Json<VisionModels>, ApiError> {
    Ok(Json(state.services.ai_engines.vision_models(&auth.actor, query.url.as_deref()).await?))
}

/// Pull a vision model from the catalog into Ollama in the background. The first one pulled
/// becomes the scene model.
#[utoipa::path(post, path = "/api/v1/hw/ai/vision-models/{name}/pull", operation_id = "pull_ai_vision_model", tag = "hardware",
    params(("name" = String, Path, description = "A name from GET /hw/ai/vision-models, e.g. qwen3-vl:4b-instruct")),
    responses((status = 202, description = "Pulling; follow it in GET /hw/ai"), (status = 403), (status = 404),
        (status = 409, description = "Something else is downloading"),
        (status = 503, description = "Ollama did not answer")),
    security(("bearer_auth" = [])))]
pub(crate) async fn pull_ai_vision_model(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.ai_engines.pull_vision(&auth.actor, &name).await?;
    Ok(StatusCode::ACCEPTED)
}

/// Remove a catalog vision model from Ollama.
#[utoipa::path(delete, path = "/api/v1/hw/ai/vision-models/{name}", operation_id = "remove_ai_vision_model", tag = "hardware",
    params(("name" = String, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409), (status = 502)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_ai_vision_model(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.ai_engines.remove_vision(&auth.actor, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}
