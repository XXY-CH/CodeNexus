use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Query, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get},
    Json, Router,
};
use codenexus_core::runtime::service::{
    no_store, parse_json_body, valid_escapes, valid_id, ErrorCode, MAX_ID_BYTES,
};
use serde::Deserialize;
use serde_json::json;

use super::CommunityState;
use crate::store::CommunityError;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscussionQuery {
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateDiscussionInput {
    #[serde(default = "default_kind")]
    kind: String,
    title: String,
    body: String,
}

fn default_kind() -> String {
    "discussion".to_owned()
}

pub(super) fn router() -> Router<CommunityState> {
    Router::new()
        .route(
            "/v2/problems/{problem_id}/discussions",
            get(list_discussions).post(create_discussion),
        )
        .route(
            "/v2/problems/{problem_id}/discussions/{post_id}",
            delete(delete_discussion),
        )
        .layer(DefaultBodyLimit::max(32 * 1024))
        .route_layer(middleware::from_fn(no_store))
}

fn community_error_response(error: &CommunityError) -> Response {
    let (status, code) = match error {
        CommunityError::NotFound => (StatusCode::NOT_FOUND, None),
        CommunityError::Forbidden => (StatusCode::FORBIDDEN, None),
        CommunityError::InvalidInput => (StatusCode::BAD_REQUEST, None),
        CommunityError::SolveRequiredForEditorial => (
            StatusCode::FORBIDDEN,
            Some(ErrorCode("editorial_requires_solve")),
        ),
    };
    let mut resp = status.into_response();
    if let Some(c) = code {
        resp.extensions_mut().insert(c);
    }
    resp
}

async fn list_discussions(
    State(state): State<CommunityState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|q| !valid_escapes(q)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(problem_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_id(&problem_id, MAX_ID_BYTES) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) =
        Query::<DiscussionQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    state
        .pool
        .dispatch(
            move |store| match store.list_discussions(&problem_id, limit) {
                Ok(posts) => Ok(Json(json!({ "posts": posts })).into_response()),
                Err(err) => match err.downcast_ref::<CommunityError>() {
                    Some(ce) => Ok(community_error_response(ce)),
                    None => Err(err),
                },
            },
        )
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

async fn create_discussion(
    State(state): State<CommunityState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let actor = state
        .pool
        .resolve_request_principal(request.headers(), &state.origin, request.method())
        .await?;
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(problem_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_id(&problem_id, MAX_ID_BYTES) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let input: CreateDiscussionInput = parse_json_body(&state, request).await?;
    state
        .pool
        .dispatch_with_principal(actor, move |store, actor| {
            match store.create_discussion(
                actor,
                &problem_id,
                &input.kind,
                &input.title,
                &input.body,
            ) {
                Ok(post) => Ok((StatusCode::CREATED, Json(post)).into_response()),
                Err(err) => match err.downcast_ref::<CommunityError>() {
                    Some(ce) => Ok(community_error_response(ce)),
                    None => Err(err),
                },
            }
        })
        .await
}

async fn delete_discussion(
    State(state): State<CommunityState>,
    path: std::result::Result<Path<(String, i64)>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let actor = state
        .pool
        .resolve_request_principal(request.headers(), &state.origin, request.method())
        .await?;
    if !valid_escapes(request.uri().path()) || request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path((problem_id, post_id)) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !valid_id(&problem_id, MAX_ID_BYTES) || post_id <= 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .pool
        .dispatch_with_principal(actor, move |store, actor| {
            match store.delete_discussion(actor, &problem_id, post_id) {
                Ok(()) => Ok(StatusCode::NO_CONTENT.into_response()),
                Err(err) => match err.downcast_ref::<CommunityError>() {
                    Some(ce) => Ok(community_error_response(ce)),
                    None => Err(err),
                },
            }
        })
        .await
}
