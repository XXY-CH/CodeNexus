use axum::{
    extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State},
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use codenexus_core::runtime::store::{OperationError, OperationScope, RejudgeOutcome};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

use super::{browser, WebState};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeQuery {
    school_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rejudge {
    request_id: String,
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/ops/submissions/{id}", get(handle))
        .route("/v2/ops/submissions/{id}/rejudge", post(handle))
        .layer(DefaultBodyLimit::max(4096))
}

async fn handle(
    State(state): State<WebState>,
    Path(id): Path<String>,
    Query(query): Query<ScopeQuery>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if id.trim().is_empty()
        || id.len() > 4096
        || id.contains('\0')
        || query
            .school_id
            .as_deref()
            .is_some_and(|id| id.trim().is_empty() || id.len() > 4096 || id.contains('\0'))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let rejudge = if request.method() == Method::POST {
        let body = tokio::time::timeout(
            Duration::from_secs(5),
            Json::<Rejudge>::from_request(request, &state),
        )
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|err| {
            if err.status() == StatusCode::UNPROCESSABLE_ENTITY {
                StatusCode::BAD_REQUEST
            } else {
                err.status()
            }
        })?;
        Some(body.0)
    } else {
        None
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let scope = query
                .school_id
                .as_deref()
                .map_or(OperationScope::Site, OperationScope::School);
            let result = if let Some(body) = rejudge {
                store
                    .rejudge_submission(actor, scope, &id, &body.request_id)
                    .map(|result| match result {
                        RejudgeOutcome::Requeued => {
                            (StatusCode::ACCEPTED, Json(json!({"outcome":"requeued"})))
                                .into_response()
                        }
                        RejudgeOutcome::AlreadyRequested => {
                            Json(json!({"outcome":"already_requested"})).into_response()
                        }
                        RejudgeOutcome::NotFound => StatusCode::NOT_FOUND.into_response(),
                    })
            } else {
                store
                    .operational_submission(actor, scope, &id)
                    .map(|result| match result {
                        Some(record) => Json(record).into_response(),
                        None => StatusCode::NOT_FOUND.into_response(),
                    })
            };
            match result {
                Err(error) => match error.downcast_ref::<OperationError>() {
                    Some(OperationError::AccessDenied) => Ok(StatusCode::FORBIDDEN.into_response()),
                    Some(OperationError::InvalidKey) => Ok(StatusCode::BAD_REQUEST.into_response()),
                    None => Err(error),
                },
                Ok(response) => Ok(response),
            }
        })
        .await
}
