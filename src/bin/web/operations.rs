use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::{Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use codenexus_core::runtime::{
    store::{
        CorrectionContext, CorrectionOutcome, CorrectionRequest, OperationError, OperationScope,
        RejudgeOutcome,
    },
    Result,
};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

use super::{api_errors::ErrorCode, browser, teaching, WebState};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeQuery {
    school_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rejudge {
    request_id: String,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Correction {
    context: Context,
    problem_id: String,
    original_revision: String,
    expected_judge_revision: String,
    judge_revision: String,
    request_id: String,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Context {
    Practice {},
    Assignment {
        class_id: String,
        assignment_id: String,
    },
    Contest {
        contest_id: String,
    },
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/ops/status", get(status))
        .route("/v2/ops/submissions/{id}", get(handle))
        .route("/v2/ops/submissions/{id}/rejudge", post(handle))
        .route("/v2/ops/corrections", post(correct))
        .layer(DefaultBodyLimit::max(4096))
        .route_layer(middleware::from_fn(browser::no_store))
}

fn identifier(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 4096 && !id.chars().any(char::is_control)
}

impl ScopeQuery {
    fn scope(&self) -> OperationScope<'_> {
        self.school_id
            .as_deref()
            .map_or(OperationScope::Site, OperationScope::School)
    }

    fn validate(&self) -> std::result::Result<(), StatusCode> {
        if self.school_id.as_deref().is_none_or(identifier) {
            Ok(())
        } else {
            Err(StatusCode::BAD_REQUEST)
        }
    }
}

async fn body<T: serde::de::DeserializeOwned>(
    request: Request,
    state: &WebState,
) -> std::result::Result<T, StatusCode> {
    tokio::time::timeout(
        Duration::from_secs(5),
        Json::<T>::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map(|body| body.0)
    .map_err(|err| match err.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })
}

fn operation_response(result: Result<Response>) -> Result<Response> {
    match result {
        Ok(response) => Ok(response),
        Err(error) => {
            let (status, code) = match error.downcast_ref::<OperationError>() {
                Some(OperationError::AccessDenied) => (StatusCode::FORBIDDEN, None),
                Some(OperationError::SameCorrectionRevision) => (
                    StatusCode::BAD_REQUEST,
                    Some(ErrorCode("same_correction_revision")),
                ),
                Some(OperationError::InvalidKey) => (
                    StatusCode::BAD_REQUEST,
                    Some(ErrorCode("invalid_request_key")),
                ),
                Some(OperationError::CorrectionKeyConflict) => (
                    StatusCode::CONFLICT,
                    Some(ErrorCode("correction_key_conflict")),
                ),
                None => return Err(error),
            };
            let mut resp = status.into_response();
            if let Some(c) = code {
                resp.extensions_mut().insert(c);
            }
            Ok(resp)
        }
    }
}

async fn status(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let query = parse_scope_query(request.uri())?;
    let samples_enabled = state.gateway.samples.is_some();
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let res = store.operational_health(actor, query.scope()).map(|h| {
                Json(json!({
                    "queued_python": h.queued_python,
                    "running_python": h.running_python,
                    "queued_cpp": h.queued_cpp,
                    "running_cpp": h.running_cpp,
                    "finished_last_hour": h.finished_last_hour,
                    "system_errors_last_hour": h.system_errors_last_hour,
                    "enabled_languages": h.enabled_languages,
                    "samples_enabled": samples_enabled,
                }))
                .into_response()
            });
            operation_response(res)
        })
        .await
}

fn parse_scope_query(uri: &axum::http::Uri) -> std::result::Result<ScopeQuery, StatusCode> {
    if !teaching::valid_escapes(uri.path())
        || uri.query().is_some_and(|raw| !teaching::valid_escapes(raw))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) = Query::<ScopeQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    query.validate()?;
    Ok(query)
}

async fn correct(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let query = parse_scope_query(request.uri())?;
    let input: Correction = body(request, &state).await?;
    if ![
        &input.problem_id,
        &input.original_revision,
        &input.expected_judge_revision,
        &input.judge_revision,
    ]
    .into_iter()
    .all(|id| identifier(id))
        || input
            .reason
            .as_deref()
            .is_some_and(|r| r.len() > 512 || r.chars().any(char::is_control))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let context = match &input.context {
                Context::Practice {} => CorrectionContext::Practice,
                Context::Assignment {
                    class_id,
                    assignment_id,
                } if identifier(class_id) && identifier(assignment_id) => {
                    CorrectionContext::Assignment {
                        class_id,
                        assignment_id,
                    }
                }
                Context::Contest { contest_id } if identifier(contest_id) => {
                    CorrectionContext::Contest { contest_id }
                }
                _ => return Ok(StatusCode::BAD_REQUEST.into_response()),
            };
            let result = store
                .rejudge_with_correction(
                    actor,
                    query.scope(),
                    CorrectionRequest {
                        context,
                        problem_id: &input.problem_id,
                        original_revision: &input.original_revision,
                        expected_judge_revision: &input.expected_judge_revision,
                        judge_revision: &input.judge_revision,
                        key: &input.request_id,
                    },
                )
                .map(|outcome| match outcome {
                    CorrectionOutcome::Requeued { submissions } => (
                        StatusCode::ACCEPTED,
                        Json(json!({"outcome":"requeued","submissions":submissions})),
                    )
                        .into_response(),
                    CorrectionOutcome::AlreadyRequested { submissions } => {
                        Json(json!({"outcome":"already_requested","submissions":submissions}))
                            .into_response()
                    }
                    CorrectionOutcome::NotFound => StatusCode::NOT_FOUND.into_response(),
                    CorrectionOutcome::RevisionChanged => (
                        StatusCode::CONFLICT,
                        Json(json!({"outcome":"revision_changed"})),
                    )
                        .into_response(),
                });
            operation_response(result)
        })
        .await
}

async fn handle(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let query = parse_scope_query(request.uri())?;
    let Path(id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !identifier(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let rejudge = if request.method() == Method::POST {
        let parsed = body::<Rejudge>(request, &state).await?;
        if parsed
            .reason
            .as_deref()
            .is_some_and(|r| r.len() > 512 || r.chars().any(char::is_control))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Some(parsed)
    } else {
        None
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let scope = query.scope();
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
            operation_response(result)
        })
        .await
}
