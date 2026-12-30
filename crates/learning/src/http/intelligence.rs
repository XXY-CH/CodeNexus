use std::collections::HashMap;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Query, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use codenexus_core::runtime::{
    service::{no_store, valid_escapes, valid_id, ErrorCode, MAX_ID_BYTES},
    store::IntelligenceError,
};
use serde::Deserialize;

use super::LearningState;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitQuery {
    limit: Option<usize>,
}

pub(super) fn router() -> Router<LearningState> {
    Router::new()
        .route("/v2/me/recommendations", get(my_recommendations))
        .route(
            "/v2/users/{user_id}/growth-portfolio",
            get(user_growth_portfolio),
        )
        .route_layer(middleware::from_fn(no_store))
        .layer(DefaultBodyLimit::max(32 * 1024))
}

fn intelligence_err_response(err: &IntelligenceError) -> Response {
    let (status, code) = match err {
        IntelligenceError::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
        IntelligenceError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
        IntelligenceError::InvalidInput(c) => (StatusCode::BAD_REQUEST, *c),
    };
    let mut resp = status.into_response();
    resp.extensions_mut().insert(ErrorCode(code));
    resp
}

async fn my_recommendations(
    State(state): State<LearningState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let actor = state
        .pool
        .resolve_request_principal(request.headers(), &state.origin, request.method())
        .await?;
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|q| !valid_escapes(q)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) =
        Query::<LimitQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = query.limit.unwrap_or(5);
    if !(1..=20).contains(&limit) {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .pool
        .dispatch_with_principal(actor, move |store, actor| {
            let res = store.recommend_next_problems(actor, limit)?;
            Ok(Json(res).into_response())
        })
        .await
}

async fn user_growth_portfolio(
    State(state): State<LearningState>,
    path: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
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
    let Path(mut params) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let user_id = params
        .remove("user_id")
        .filter(|id| valid_id(id, MAX_ID_BYTES))
        .ok_or(StatusCode::BAD_REQUEST)?;

    state
        .pool
        .dispatch_with_principal(actor, move |store, actor| {
            match store.user_growth_portfolio(actor, &user_id) {
                Ok(portfolio) => Ok(Json(portfolio).into_response()),
                Err(err) => {
                    if let Some(ie) = err.downcast_ref::<IntelligenceError>() {
                        Ok(intelligence_err_response(ie))
                    } else {
                        Err(err)
                    }
                }
            }
        })
        .await
}
