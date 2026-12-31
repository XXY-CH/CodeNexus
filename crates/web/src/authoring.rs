use std::time::Duration;

use axum::{
    body::to_bytes,
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::{header, StatusCode, Uri},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use codenexus_core::{
    ide::PublicSample,
    identity::{Principal, Role},
    progression::Difficulty,
    runtime::{
        runner::{ExecutionLimits, TimePolicy},
        store::{
            catalog::{AuthoringError, DraftDetail, ProblemPublication, TeacherRevision},
            ProblemDetail, ProblemPrefix, PublicProblem, Store, MAX_ALLOCATE_BATCH,
        },
        testdata_zip, IoMode, Result, Subtask, TestCase,
    },
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tokio::{sync::Semaphore, time::timeout};

use super::{browser, WebState};

// Allow JSON escaping of large test packages, samples, and statements (NOI/CSP scale).
const MAX_DRAFT_JSON: usize = 192 * 1024 * 1024;
static DRAFT_UPLOADS: Semaphore = Semaphore::const_new(2);
type HttpResult<T> = std::result::Result<T, StatusCode>;

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/teacher/problems", get(problems))
        .route(
            "/v2/teacher/problems/allocate-id",
            post(allocate_id).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/v2/teacher/problems/{id}/revisions", get(revisions))
        .route(
            "/v2/teacher/problems/{id}/draft/judge",
            put(save_judge).layer(DefaultBodyLimit::max(400 * 1024)),
        )
        .route(
            "/v2/teacher/problems/{id}/revisions/{revision}",
            get(released),
        )
        .route(
            "/v2/teacher/problems/{id}/draft",
            get(draft).merge(put(save).layer(DefaultBodyLimit::max(MAX_DRAFT_JSON))),
        )
        .route(
            "/v2/teacher/problems/{id}/testdata.zip",
            get(download_testdata_zip)
                .post(upload_testdata_zip)
                .layer(DefaultBodyLimit::max(128 * 1024 * 1024)),
        )
        .route(
            "/v2/teacher/problems/{id}/publish",
            post(publish).layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/v2/teacher/problems/{id}/publication",
            put(publication).layer(DefaultBodyLimit::max(4096)),
        )
        .route_layer(middleware::from_fn(browser::no_store))
}

pub(super) fn token<'a>(state: &WebState, request: &'a Request) -> HttpResult<&'a str> {
    browser::authenticated_token(request.headers(), &state.origin, request.method())
}

pub(super) async fn teacher(
    state: &WebState,
    token: &str,
    action: impl FnOnce(&mut Store, &Principal) -> Result<Response> + Send + 'static,
) -> HttpResult<Response> {
    state
        .browser
        .dispatch_authenticated(token, move |store, viewer| {
            if viewer.role() != Role::Teacher {
                return Ok(StatusCode::FORBIDDEN.into_response());
            }
            action(store, viewer)
        })
        .await
}

pub(super) fn identifier(value: &str) -> bool {
    value.len() <= 256 && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

pub(super) fn valid_escapes(text: &str) -> bool {
    text.bytes().enumerate().all(|(index, byte)| {
        byte != b'%'
            || text
                .as_bytes()
                .get(index + 1..index + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

fn parameter(
    path: std::result::Result<Path<String>, PathRejection>,
    uri: &Uri,
) -> HttpResult<String> {
    let Path(value) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if identifier(&value) && valid_escapes(uri.path()) {
        Ok(value)
    } else {
        Err(StatusCode::BAD_REQUEST)
    }
}

fn query<T: DeserializeOwned>(uri: &Uri) -> HttpResult<T> {
    if let Some(raw) = uri.query() {
        if !valid_escapes(raw)
            || percent_encoding::percent_decode_str(raw)
                .decode_utf8()
                .is_err()
        {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    Query::<T>::try_from_uri(uri)
        .map(|Query(query)| query)
        .map_err(|_| StatusCode::BAD_REQUEST)
}

pub(super) async fn body<T: DeserializeOwned>(state: &WebState, request: Request) -> HttpResult<T> {
    Json::<T>::from_request(request, state)
        .await
        .map(|Json(value)| value)
        .map_err(|error| match error.status() {
            StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
            status => status,
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    after: Option<String>,
    limit: Option<u16>,
}

impl Page {
    fn read(uri: &Uri) -> HttpResult<Self> {
        let page: Self = query(uri)?;
        if page
            .after
            .as_deref()
            .is_some_and(|after| !identifier(after))
            || !(1..=100).contains(&page.limit())
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(page)
    }

    fn limit(&self) -> u16 {
        self.limit.unwrap_or(20)
    }

    fn next<T>(&self, rows: &[T], cursor: impl FnOnce(&T) -> &String) -> Option<String> {
        rows.last()
            .filter(|_| rows.len() == usize::from(self.limit()))
            .map(|row| cursor(row).clone())
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllocateIdInput {
    #[serde(default)]
    prefix: ProblemPrefix,
    #[serde(default)]
    count: Option<usize>,
}

#[derive(Serialize)]
struct AllocateIdResponse {
    prefix: ProblemPrefix,
    problem_id: String,
    problem_ids: Vec<String>,
}

async fn allocate_id(State(state): State<WebState>, request: Request) -> HttpResult<Response> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = token(&state, &request)?.to_owned();
    let bytes = timeout(Duration::from_secs(5), to_bytes(request.into_body(), 4096))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let input: AllocateIdInput = if bytes.iter().all(u8::is_ascii_whitespace) {
        AllocateIdInput::default()
    } else {
        serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?
    };
    let count = input.count.unwrap_or(1);
    if !(1..=MAX_ALLOCATE_BATCH).contains(&count) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let prefix = input.prefix;
    teacher(&state, &token, move |store, _| {
        let problem_ids = store.allocate_problem_ids(prefix, count)?;
        let problem_id = problem_ids[0].clone();
        Ok(Json(AllocateIdResponse {
            prefix,
            problem_id,
            problem_ids,
        })
        .into_response())
    })
    .await
}

#[derive(Serialize)]
struct ProblemPage {
    problems: Vec<String>,
    next: Option<String>,
}

#[derive(Serialize)]
struct RevisionPage {
    revisions: Vec<TeacherRevision>,
    next: Option<String>,
}

async fn problems(State(state): State<WebState>, request: Request) -> HttpResult<Response> {
    let token = token(&state, &request)?;
    let page = Page::read(request.uri())?;
    teacher(&state, token, move |store, viewer| {
        let problems = store.authored_problem_ids(viewer, page.after.as_deref(), page.limit())?;
        let next = page.next(&problems, |problem| problem);
        Ok(Json(ProblemPage { problems, next }).into_response())
    })
    .await
}

async fn revisions(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = token(&state, &request)?;
    let id = parameter(path, request.uri())?;
    let page = Page::read(request.uri())?;
    teacher(&state, token, move |store, viewer| {
        let revisions =
            store.teacher_problem_revisions(viewer, &id, page.after.as_deref(), page.limit())?;
        let next = page.next(&revisions, |revision| &revision.revision);
        Ok(Json(RevisionPage { revisions, next }).into_response())
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionQuery {
    revision: String,
}

fn revision(uri: &Uri) -> HttpResult<String> {
    let RevisionQuery { revision } = query(uri)?;
    if identifier(&revision) {
        Ok(revision)
    } else {
        Err(StatusCode::BAD_REQUEST)
    }
}

#[derive(Serialize)]
struct AuthorDetail {
    problem: ProblemDetail,
    hidden_cases: Vec<TestCase>,
    subtasks: Vec<Subtask>,
    checker_source: Option<String>,
    interactor_source: Option<String>,
}

fn found(detail: Option<DraftDetail>) -> Response {
    match detail {
        Some(detail) => Json(AuthorDetail {
            problem: detail.problem,
            hidden_cases: detail.hidden_cases,
            subtasks: detail.subtasks,
            checker_source: detail.checker_source,
            interactor_source: detail.interactor_source,
        })
        .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum JudgeInput {
    Text {},
    Checker {
        source: String,
    },
    Interactive {
        source: String,
    },
    AnswerOnly {
        #[serde(default)]
        checker_source: Option<String>,
    },
}

async fn save_judge(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = token(&state, &request)?.to_owned();
    let id = parameter(path, request.uri())?;
    let revision = revision(request.uri())?;
    let input = timeout(Duration::from_secs(5), body(&state, request))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)??;
    teacher(&state, &token, move |store, viewer| {
        let (checker, interactor, answer_only) = match &input {
            JudgeInput::Text {} => (None, None, false),
            JudgeInput::Checker { source } => (Some(source.as_str()), None, false),
            JudgeInput::Interactive { source } => (None, Some(source.as_str()), false),
            JudgeInput::AnswerOnly { checker_source } => (
                checker_source.as_deref().filter(|s| !s.trim().is_empty()),
                None,
                true,
            ),
        };
        changed(store.set_draft_judge_mode(
            viewer,
            &id,
            &revision,
            checker,
            interactor,
            answer_only,
        ))
    })
    .await
}

fn invalid_testdata_zip(error: impl std::fmt::Display) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({
            "error": "invalid_testdata_zip",
            "message": error.to_string(),
        })),
    )
        .into_response()
}

async fn download_testdata_zip(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = token(&state, &request)?;
    let id = parameter(path, request.uri())?;
    let revision = revision(request.uri())?;
    teacher(&state, token, move |store, viewer| {
        let detail = match store.problem_draft(viewer, &id, &revision)? {
            Some(d) => Some(d),
            None => store.authored_problem_version(viewer, &id, &revision)?,
        };
        let Some(detail) = detail else {
            return Ok(StatusCode::NOT_FOUND.into_response());
        };
        let cfg = serde_json::to_vec_pretty(&serde_json::json!({
            "problem_id": detail.problem.entry.problem_id,
            "revision": detail.problem.entry.revision,
            "limits": detail.problem.limits,
            "time_limit_ms": detail.problem.limits.time_ms(),
            "memory_limit_mib": detail.problem.limits.memory_mib(),
            "io_mode": detail.problem.io_mode,
            "io_filename": detail.problem.io_filename,
            "answer_only": detail.problem.answer_only,
        }))?;
        let zip_bytes = match testdata_zip::build_testdata_zip(
            &detail.hidden_cases,
            &detail.subtasks,
            Some(&cfg),
        ) {
            Ok(bytes) => bytes,
            Err(error) => return Ok(invalid_testdata_zip(error)),
        };
        let safe_name: String = format!("{id}-{revision}-testdata.zip")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Ok((
            [
                (header::CONTENT_TYPE, "application/zip".to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{safe_name}\""),
                ),
            ],
            zip_bytes,
        )
            .into_response())
    })
    .await
}

async fn upload_testdata_zip(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = token(&state, &request)?.to_owned();
    let id = parameter(path, request.uri())?;
    let revision = revision(request.uri())?;
    let preflight = teacher(&state, &token, |_, _| {
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await?;
    if preflight.status() != StatusCode::NO_CONTENT {
        return Ok(preflight);
    }
    let upload = DRAFT_UPLOADS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let bytes = timeout(
        Duration::from_secs(60),
        to_bytes(request.into_body(), 128 * 1024 * 1024),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let parsed = match testdata_zip::parse_testdata_zip(&bytes) {
        Ok(p) => p,
        Err(error) => return Ok(invalid_testdata_zip(error)),
    };
    teacher(&state, &token, move |store, viewer| {
        let _upload = upload;
        let res =
            store.replace_draft_testdata(viewer, &id, &revision, &parsed.cases, &parsed.subtasks);
        match res {
            Ok(()) => Ok(Json(serde_json::json!({
                "case_count": parsed.cases.len(),
                "subtasks": parsed.subtasks,
                "paired_files": parsed.paired_files,
                "warnings": parsed.warnings,
            }))
            .into_response()),
            Err(error) => changed(Err(error)),
        }
    })
    .await
}

async fn draft(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = token(&state, &request)?;
    let id = parameter(path, request.uri())?;
    let revision = revision(request.uri())?;
    teacher(&state, token, move |store, viewer| {
        Ok(found(store.problem_draft(viewer, &id, &revision)?))
    })
    .await
}

async fn released(
    State(state): State<WebState>,
    path: std::result::Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = token(&state, &request)?;
    let Path((id, revision)) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if request.uri().query().is_some()
        || !valid_escapes(request.uri().path())
        || !identifier(&id)
        || !identifier(&revision)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    teacher(&state, token, move |store, viewer| {
        Ok(found(
            store.authored_problem_version(viewer, &id, &revision)?,
        ))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftInput {
    title: String,
    statement: String,
    difficulty: Difficulty,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    samples: Vec<SampleInput>,
    #[serde(default)]
    hidden_cases: Vec<TestCase>,
    #[serde(default)]
    subtasks: Vec<Subtask>,
    #[serde(default)]
    io_mode: IoMode,
    #[serde(default)]
    io_filename: Option<String>,
    limits: Option<LimitsInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleInput {
    id: String,
    input: String,
    expected: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsInput {
    #[serde(default)]
    time_policy: TimePolicy,
    time_ms: u32,
    memory_mib: u32,
}

async fn save(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = token(&state, &request)?.to_owned();
    let id = parameter(path, request.uri())?;
    let revision = revision(request.uri())?;
    let preflight = teacher(&state, &token, |_, _| {
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await?;
    if preflight.status() != StatusCode::NO_CONTENT {
        return Ok(preflight);
    }
    let upload = DRAFT_UPLOADS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let input: DraftInput = timeout(Duration::from_secs(60), body(&state, request))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)??;
    let invalid = StatusCode::BAD_REQUEST;
    if input.title.contains('\0')
        || input.statement.contains('\0')
        || input.tags.iter().any(|tag| tag.contains('\0'))
    {
        return Err(invalid);
    }
    let limits = match input.limits {
        Some(limits) => ExecutionLimits::new(limits.time_ms, limits.memory_mib)
            .map_err(|_| invalid)?
            .with_time_policy(limits.time_policy),
        None => ExecutionLimits::default(),
    };
    let samples = input
        .samples
        .into_iter()
        .map(|sample| {
            if !identifier(&sample.id)
                || sample.input.contains('\0')
                || sample.expected.contains('\0')
            {
                return Err(invalid);
            }
            PublicSample::new(sample.id, sample.input, sample.expected).map_err(|_| invalid)
        })
        .collect::<HttpResult<Vec<_>>>()?;
    teacher(&state, &token, move |store, viewer| {
        let _upload = upload;
        let tags: Vec<_> = input.tags.iter().map(String::as_str).collect();
        let problem = PublicProblem {
            problem_id: &id,
            revision: &revision,
            title: &input.title,
            statement: &input.statement,
            difficulty: input.difficulty,
            tags: &tags,
            samples: &samples,
        };
        changed(store.save_problem_draft_full(
            viewer,
            problem,
            &input.hidden_cases,
            limits,
            &input.subtasks,
            input.io_mode,
            input.io_filename.as_deref(),
        ))
    })
    .await
}

#[derive(Deserialize)]
#[serde(tag = "visibility", rename_all = "snake_case", deny_unknown_fields)]
enum PublicationInput {
    Scoped {},
    PublicNow {},
    PublicAt { public_at: i64 },
}

async fn publish(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    change_visibility(state, path, request, Store::publish_problem_draft).await
}

async fn publication(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    change_visibility(state, path, request, Store::set_problem_publication).await
}

async fn change_visibility(
    state: WebState,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
    change: fn(&mut Store, &Principal, &str, &str, ProblemPublication) -> Result<()>,
) -> HttpResult<Response> {
    let token = token(&state, &request)?.to_owned();
    let id = parameter(path, request.uri())?;
    let revision = revision(request.uri())?;
    let visibility = match timeout(Duration::from_secs(5), body(&state, request))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)??
    {
        PublicationInput::Scoped {} => ProblemPublication::Scoped,
        PublicationInput::PublicNow {} => ProblemPublication::PublicNow,
        PublicationInput::PublicAt { public_at } => ProblemPublication::PublicAt(public_at),
    };
    teacher(&state, &token, move |store, viewer| {
        changed(change(store, viewer, &id, &revision, visibility))
    })
    .await
}

fn changed(result: Result<()>) -> Result<Response> {
    let status = match result {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(error) => match error.downcast_ref::<AuthoringError>() {
            Some(AuthoringError::Invalid(_)) => StatusCode::BAD_REQUEST,
            Some(AuthoringError::Missing(_)) => StatusCode::NOT_FOUND,
            Some(AuthoringError::Conflict(_)) => StatusCode::CONFLICT,
            None => return Err(error),
        },
    };
    Ok(status.into_response())
}
