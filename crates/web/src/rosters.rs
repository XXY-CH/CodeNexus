//! School student batch-import endpoint (Core domain: writes `accounts`).
//! School roster management lives in `codenexus-teaching`.

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    Json, Router,
};
use codenexus_core::{identity::Role, runtime::store::BatchAccountInput};

use super::{browser, operations, WebState};

const MAX_JSON: usize = 2 * 1024 * 1024;
type HttpResult<T> = std::result::Result<T, StatusCode>;

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route(
            "/v2/schools/{school_id}/accounts/batch-import",
            axum::routing::post(school_batch_import_students),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON))
}

async fn school_batch_import_students(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if request.uri().query().is_some() || !super::personal::valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(school_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if school_id.trim().is_empty()
        || school_id.len() > 128
        || school_id.chars().any(char::is_control)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let input =
        operations::body_with_limit::<operations::BatchImportBody>(request, 256 * 1024).await?;
    let items: Vec<BatchAccountInput> = input
        .accounts
        .iter()
        .map(|entry| BatchAccountInput {
            id: entry.id.clone(),
            password: entry.password.clone(),
            role: Some(Role::Student),
        })
        .collect();
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .batch_import_accounts(actor, Some(&school_id), &items)
                .map(|report| Json(report).into_response());
            operations::operation_response(result)
        })
        .await
}
