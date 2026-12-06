use std::time::Duration;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::{StatusCode, Uri},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use codenexus_core::{
    identity::Role,
    runtime::store::catalog::problem_similarity::{
        valid_references, RevisionKey, SavedReference, MAX_REFERENCE_JSON,
    },
    similarity::compare_problems,
};
use serde::{Deserialize, Serialize};
use tokio::{sync::Semaphore, time::timeout};

use super::{authoring, browser, WebState};

const BODY_TIMEOUT: Duration = Duration::from_secs(10);
static REFERENCE_UPLOADS: Semaphore = Semaphore::const_new(2);
static COMPARISONS: Semaphore = Semaphore::const_new(2);
type HttpResult<T> = Result<T, StatusCode>;

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route(
            "/v2/teacher/problems/{id}/revisions/{revision}/reference-solutions",
            get(read_references)
                .merge(put(replace_references).layer(DefaultBodyLimit::max(MAX_REFERENCE_JSON))),
        )
        .route(
            "/v2/teacher/problems/similarity",
            post(compare).layer(DefaultBodyLimit::max(2 * MAX_REFERENCE_JSON)),
        )
        .route_layer(middleware::from_fn(browser::no_store))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct References {
    references: Vec<SavedReference>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Comparison {
    left: RevisionKey,
    right: RevisionKey,
    left_references: Option<Vec<SavedReference>>,
    right_references: Option<Vec<SavedReference>>,
}

fn valid_key(key: &RevisionKey) -> bool {
    authoring::identifier(&key.problem_id) && authoring::identifier(&key.revision)
}

fn revision_key(
    path: Result<Path<(String, String)>, PathRejection>,
    uri: &Uri,
) -> HttpResult<RevisionKey> {
    let Path((problem_id, revision)) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let key = RevisionKey {
        problem_id,
        revision,
    };
    if !valid_key(&key) || !authoring::valid_escapes(uri.path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(key)
}

async fn read_references(
    State(state): State<WebState>,
    path: Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = authoring::token(&state, &request)?;
    let key = revision_key(path, request.uri())?;
    authoring::teacher(&state, token, move |store, teacher| {
        Ok(match store.problem_references(teacher, &key)? {
            Some(references) => Json(References { references }).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        })
    })
    .await
}

async fn replace_references(
    State(state): State<WebState>,
    path: Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = authoring::token(&state, &request)?.to_owned();
    let key = revision_key(path, request.uri())?;
    let preflight = authoring::teacher(&state, &token, |_, _| {
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await?;
    if preflight.status() != StatusCode::NO_CONTENT {
        return Ok(preflight);
    }
    let permit = REFERENCE_UPLOADS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let input: References = timeout(BODY_TIMEOUT, authoring::body(&state, request))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)??;
    if !valid_references(&input.references) {
        return Err(StatusCode::BAD_REQUEST);
    }
    authoring::teacher(&state, &token, move |store, teacher| {
        let _permit = permit;
        Ok(
            if store.replace_problem_references(teacher, &key, &input.references)? {
                StatusCode::NO_CONTENT
            } else {
                StatusCode::NOT_FOUND
            }
            .into_response(),
        )
    })
    .await
}

async fn compare(State(state): State<WebState>, request: Request) -> HttpResult<Response> {
    let token = authoring::token(&state, &request)?.to_owned();
    let preflight = authoring::teacher(&state, &token, |_, _| {
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await?;
    if preflight.status() != StatusCode::NO_CONTENT {
        return Ok(preflight);
    }
    let permit = COMPARISONS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let input: Comparison = timeout(BODY_TIMEOUT, authoring::body(&state, request))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)??;
    if !valid_key(&input.left) || !valid_key(&input.right) {
        return Err(StatusCode::BAD_REQUEST);
    }
    if [&input.left_references, &input.right_references]
        .into_iter()
        .flatten()
        .any(|references| !valid_references(references))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let [left, right] = state
        .browser
        .dispatch_authenticated(&token, move |store, teacher| {
            if teacher.role() != Role::Teacher {
                return Ok(Err(StatusCode::FORBIDDEN));
            }
            Ok(store
                .similarity_references(teacher, [&input.left, &input.right])?
                .map(|[left, right]| {
                    [
                        input.left_references.unwrap_or(left),
                        input.right_references.unwrap_or(right),
                    ]
                })
                .ok_or(StatusCode::NOT_FOUND))
        })
        .await??;
    let evidence = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let left: Vec<_> = left.iter().map(SavedReference::as_reference).collect();
        let right: Vec<_> = right.iter().map(SavedReference::as_reference).collect();
        compare_problems(&left, &right)
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(Json(evidence).into_response())
}
