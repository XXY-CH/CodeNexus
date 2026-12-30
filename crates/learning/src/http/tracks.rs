use std::time::Duration;

use axum::{
    body::to_bytes,
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use codenexus_core::runtime::{
    service::{authenticated_token, no_store, optional_token},
    store::TrackMediaError,
    RuntimeError,
};
use serde_json::json;
use tokio::time::timeout;

use super::LearningState;
use crate::store::TrainingTrackInput;

pub(super) fn router() -> Router<LearningState> {
    Router::new()
        .route("/v2/tracks", get(list_tracks).post(upsert_track))
        .route("/v2/tracks/{track_id}", get(get_track).delete(delete_track))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .route_layer(middleware::from_fn(no_store))
}

fn track_err(err: RuntimeError) -> Response {
    if let Some(e) = err.downcast_ref::<TrackMediaError>() {
        return match e {
            TrackMediaError::Forbidden => StatusCode::FORBIDDEN.into_response(),
            TrackMediaError::NotFound => StatusCode::NOT_FOUND.into_response(),
            TrackMediaError::Invalid(msg) => (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_request", "message": msg })),
            )
                .into_response(),
        };
    }
    tracing::error!("track error: {err}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

async fn list_tracks(
    State(state): State<LearningState>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = optional_token(&request);
    state
        .pool
        .dispatch(move |store| {
            let viewer = match token.as_deref() {
                Some(t) => store.session_principal(t)?,
                None => None,
            };
            let tracks = store.list_training_tracks(viewer.as_ref())?;
            Ok(Json(json!({ "tracks": tracks })).into_response())
        })
        .await
}

async fn get_track(
    State(state): State<LearningState>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Result<Response, StatusCode> {
    let Path(track_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let token = optional_token(&request);
    state
        .pool
        .dispatch(move |store| {
            let viewer = match token.as_deref() {
                Some(t) => store.session_principal(t)?,
                None => None,
            };
            match store.get_training_track(viewer.as_ref(), &track_id)? {
                Some(track) => Ok(Json(track).into_response()),
                None => Ok(StatusCode::NOT_FOUND.into_response()),
            }
        })
        .await
}

async fn upsert_track(
    State(state): State<LearningState>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = authenticated_token(request.headers(), &state.origin, request.method())?.to_owned();
    let bytes = timeout(
        Duration::from_secs(10),
        to_bytes(request.into_body(), 128 * 1024),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let input: TrainingTrackInput =
        serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .pool
        .dispatch_authenticated(&token, move |store, actor| {
            Ok(match store.upsert_training_track(actor, &input) {
                Ok(detail) => (StatusCode::CREATED, Json(detail)).into_response(),
                Err(err) => track_err(err),
            })
        })
        .await
}

async fn delete_track(
    State(state): State<LearningState>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = authenticated_token(request.headers(), &state.origin, request.method())?.to_owned();
    let Path(track_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .pool
        .dispatch_authenticated(&token, move |store, actor| {
            Ok(match store.delete_training_track(actor, &track_id) {
                Ok(true) => StatusCode::NO_CONTENT.into_response(),
                Ok(false) => StatusCode::NOT_FOUND.into_response(),
                Err(err) => track_err(err),
            })
        })
        .await
}
