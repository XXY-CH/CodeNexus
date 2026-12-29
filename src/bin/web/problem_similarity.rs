use std::time::Duration;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::{StatusCode, Uri},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use codenexus_analysis::protocol::{self, Scan};
use codenexus_core::{
    identity::Role,
    runtime::store::catalog::problem_similarity::{
        valid_references, RevisionKey, SavedReference, MAX_REFERENCE_JSON,
    },
};
use serde::{Deserialize, Serialize};
use tokio::{sync::Semaphore, time::timeout};

use super::{authoring, browser, WebState};

const BODY_TIMEOUT: Duration = Duration::from_secs(10);
static REFERENCE_UPLOADS: Semaphore = Semaphore::const_new(2);
static COMPARISONS: Semaphore = Semaphore::const_new(2);
static PLAGIARISM_SCANS: Semaphore = Semaphore::const_new(2);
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
        .route(
            "/v2/teacher/plagiarism/scan",
            post(scan_plagiarism).layer(DefaultBodyLimit::max(8192)),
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
    let backend = state.scans.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let [left, right] = [left, right].map(|side| {
        side.into_iter()
            .map(|r| protocol::Reference {
                language: r.language,
                source: r.source,
            })
            .collect()
    });
    let evidence = backend
        .run(protocol::Comparison { left, right }, permit)
        .await?;
    Ok(Json(evidence).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlagiarismScanInput {
    scope: String,
    #[serde(default)]
    class_id: Option<String>,
    #[serde(default)]
    assignment_id: Option<String>,
    #[serde(default)]
    contest_id: Option<String>,
    problem_id: String,
    #[serde(default = "default_min_cov")]
    min_coverage: f64,
}

fn default_min_cov() -> f64 {
    0.35
}

async fn scan_plagiarism(State(state): State<WebState>, request: Request) -> HttpResult<Response> {
    use codenexus_core::runtime::store::PlagiarismScope;
    let token = authoring::token(&state, &request)?.to_owned();
    let permit = PLAGIARISM_SCANS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let input: PlagiarismScanInput = timeout(BODY_TIMEOUT, authoring::body(&state, request))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)??;
    if !authoring::identifier(&input.problem_id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let scope = match input.scope.as_str() {
        "assignment" => {
            let class_id = input
                .class_id
                .filter(|s| authoring::identifier(s))
                .ok_or(StatusCode::BAD_REQUEST)?;
            let assignment_id = input
                .assignment_id
                .filter(|s| authoring::identifier(s))
                .ok_or(StatusCode::BAD_REQUEST)?;
            PlagiarismScope::Assignment {
                class_id,
                assignment_id,
            }
        }
        "contest" => {
            let contest_id = input
                .contest_id
                .filter(|s| authoring::identifier(s))
                .ok_or(StatusCode::BAD_REQUEST)?;
            PlagiarismScope::Contest { contest_id }
        }
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let pid = input.problem_id.clone();
    let snapshots = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if actor.role() != Role::Teacher {
                return Ok(Err(StatusCode::FORBIDDEN));
            }
            Ok(Ok(store.load_plagiarism_snapshots(actor, &scope, &pid)?))
        })
        .await??;
    let Some(snapshots) = snapshots else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let scan = Scan {
        set: snapshots,
        min_coverage: input.min_coverage.clamp(0.0, 1.0),
    };
    let backend = state.scans.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let report = backend.run(scan, permit).await?;
    Ok(Json(report).into_response())
}
