use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get},
    Json, Router,
};
use codenexus_core::runtime::{
    service::{no_store, parse_json_body, ErrorCode},
    store::OperationError,
    Result,
};
use serde::Deserialize;
use serde_json::json;

use super::CommunityState;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateAnnouncementInput {
    title: String,
    body: String,
    #[serde(default = "default_severity")]
    severity: String,
}

fn default_severity() -> String {
    "info".to_owned()
}

pub(super) fn router() -> Router<CommunityState> {
    Router::new()
        .route(
            "/v2/ops/announcements",
            get(list_announcements).post(create_announcement),
        )
        .route(
            "/v2/ops/announcements/{id}",
            delete(deactivate_announcement),
        )
        .layer(DefaultBodyLimit::max(8192))
        .route_layer(middleware::from_fn(no_store))
}

fn map_op_result(result: Result<Response>) -> Result<Response> {
    match result {
        Ok(resp) => Ok(resp),
        Err(err) => {
            if let Some(op) = err.downcast_ref::<OperationError>() {
                let mut resp = match op {
                    OperationError::AccessDenied | OperationError::Forbidden => {
                        StatusCode::FORBIDDEN.into_response()
                    }
                    OperationError::NotFound => StatusCode::NOT_FOUND.into_response(),
                    OperationError::InvalidInput(code) => {
                        let mut r = StatusCode::BAD_REQUEST.into_response();
                        r.extensions_mut().insert(ErrorCode(code));
                        r
                    }
                    OperationError::SameCorrectionRevision => {
                        let mut r = StatusCode::BAD_REQUEST.into_response();
                        r.extensions_mut()
                            .insert(ErrorCode("same_correction_revision"));
                        r
                    }
                    OperationError::InvalidKey => {
                        let mut r = StatusCode::BAD_REQUEST.into_response();
                        r.extensions_mut().insert(ErrorCode("invalid_request_key"));
                        r
                    }
                    OperationError::CorrectionKeyConflict => {
                        let mut r = StatusCode::CONFLICT.into_response();
                        r.extensions_mut()
                            .insert(ErrorCode("correction_key_conflict"));
                        r
                    }
                };
                if matches!(op, OperationError::AccessDenied | OperationError::Forbidden) {
                    resp.extensions_mut().insert(ErrorCode("forbidden"));
                }
                return Ok(resp);
            }
            Err(err)
        }
    }
}

async fn list_announcements(
    State(state): State<CommunityState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let actor = state
        .pool
        .resolve_request_principal(request.headers(), &state.origin, request.method())
        .await?;
    state
        .pool
        .dispatch_with_principal(actor, move |store, actor| {
            let result = store
                .list_all_announcements(actor)
                .map(|items| Json(json!({ "announcements": items })).into_response());
            map_op_result(result)
        })
        .await
}

async fn create_announcement(
    State(state): State<CommunityState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let actor = state
        .pool
        .resolve_request_principal(request.headers(), &state.origin, request.method())
        .await?;
    let input: CreateAnnouncementInput = parse_json_body(&state, request).await?;
    state
        .pool
        .dispatch_with_principal(actor, move |store, actor| {
            let result = store
                .create_announcement(actor, &input.title, &input.body, &input.severity)
                .map(|ann| (StatusCode::CREATED, Json(ann)).into_response());
            map_op_result(result)
        })
        .await
}

async fn deactivate_announcement(
    State(state): State<CommunityState>,
    path: std::result::Result<Path<i64>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let actor = state
        .pool
        .resolve_request_principal(request.headers(), &state.origin, request.method())
        .await?;
    let Path(id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if id <= 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .pool
        .dispatch_with_principal(actor, move |store, actor| {
            let result = store.deactivate_announcement(actor, id).map(|ok| {
                if ok {
                    StatusCode::NO_CONTENT.into_response()
                } else {
                    StatusCode::NOT_FOUND.into_response()
                }
            });
            map_op_result(result)
        })
        .await
}
