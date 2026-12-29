//! G2: Curated Training Tracks & Problem Media Asset Hosting routes.

use std::time::Duration;

use axum::{
    body::to_bytes,
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use codenexus_core::runtime::store::{TrackMediaError, TrainingTrackInput, MAX_MEDIA_BYTES};
use serde_json::json;
use tokio::time::timeout;

use super::{browser, feature_service::FeatureState, WebState};

pub(super) fn router() -> Router<WebState> {
    let media_upload = Router::new()
        .route("/v2/teacher/media", post(upload_media))
        .layer(DefaultBodyLimit::max(MAX_MEDIA_BYTES + 1024))
        .route_layer(middleware::from_fn(browser::no_store));

    let media_read = Router::new().route("/v2/media/{media_id}", get(get_media));

    media_upload.merge(media_read)
}

pub(super) fn learning_routes() -> Router<FeatureState> {
    Router::new()
        .route("/v2/tracks", get(list_tracks).post(upsert_track))
        .route("/v2/tracks/{track_id}", get(get_track).delete(delete_track))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .route_layer(middleware::from_fn(browser::no_store))
}

fn track_media_err(err: codenexus_core::runtime::RuntimeError) -> Response {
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
    tracing::error!("track/media error: {err}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

fn optional_token(request: &Request) -> Option<String> {
    if let Some(auth) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| !t.is_empty())
    {
        return Some(auth.to_owned());
    }
    browser::session_token(request.headers()).map(str::to_owned)
}

async fn list_tracks(
    State(state): State<FeatureState>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = optional_token(&request);
    state
        .browser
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
    State(state): State<FeatureState>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Result<Response, StatusCode> {
    let Path(track_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let token = optional_token(&request);
    state
        .browser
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
    State(state): State<FeatureState>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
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
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            Ok(match store.upsert_training_track(actor, &input) {
                Ok(detail) => (StatusCode::CREATED, Json(detail)).into_response(),
                Err(err) => track_media_err(err),
            })
        })
        .await
}

async fn delete_track(
    State(state): State<FeatureState>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Path(track_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            Ok(match store.delete_training_track(actor, &track_id) {
                Ok(true) => StatusCode::NO_CONTENT.into_response(),
                Ok(false) => StatusCode::NOT_FOUND.into_response(),
                Err(err) => track_media_err(err),
            })
        })
        .await
}

async fn upload_media(
    State(state): State<WebState>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let bytes = timeout(
        Duration::from_secs(20),
        to_bytes(request.into_body(), MAX_MEDIA_BYTES + 1024),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    if bytes.len() > MAX_MEDIA_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            Ok(match store.upload_media_asset(actor, &bytes) {
                Ok(meta) => (StatusCode::CREATED, Json(meta)).into_response(),
                Err(err) => track_media_err(err),
            })
        })
        .await
}

async fn get_media(
    State(state): State<WebState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Response, StatusCode> {
    let Path(media_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .browser
        .dispatch(move |store| match store.get_media_asset(&media_id)? {
            Some((content_type, bytes)) => {
                let mut resp = Response::new(axum::body::Body::from(bytes));
                let headers = resp.headers_mut();
                if let Ok(ct) = HeaderValue::from_str(&content_type) {
                    headers.insert(header::CONTENT_TYPE, ct);
                }
                headers.insert(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                );
                headers.insert(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("default-src 'none'"),
                );
                headers.insert(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=31536000, immutable"),
                );
                Ok(resp)
            }
            None => Ok(StatusCode::NOT_FOUND.into_response()),
        })
        .await
}
