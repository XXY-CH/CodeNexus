//! Core classroom read & student assignment submission routes.
//! Assignment publishing and teacher reports/CSV exports live in `codenexus-teaching`.

use std::{collections::HashMap, time::Duration};

use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::{StatusCode, Uri},
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    ide::{Language, MAX_SOURCE_BYTES},
    identity::{Principal, Role},
    judging::SubmissionContext,
    runtime::{
        store::{AssignmentReceipt, HistoryCursor, Store},
        Result,
    },
};
use percent_encoding::percent_decode_str;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::json;

use super::{api_errors::ErrorCode, browser, WebState};

const ASSIGNMENTS: &str = "/v2/classes/{class}/assignments";
const ASSIGNMENT: &str = "/v2/classes/{class}/assignments/{assignment}";
pub(super) const MAX_ID_BYTES: usize = 4096;
const MAX_JSON_BYTES: usize = MAX_SOURCE_BYTES * 6 + 4096;

type HttpResult<T> = std::result::Result<T, StatusCode>;

#[derive(Clone, Copy)]
enum Resource {
    Classes,
    Assignments,
    Detail,
    Problem,
    Submit,
    Grade,
    History,
    Source,
}

pub(super) fn router() -> Router<WebState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route("/v2/me/classes", route(M::GET, Classes))
        .route(ASSIGNMENTS, route(M::GET, Assignments))
        .route(ASSIGNMENT, route(M::GET, Detail))
        .route(&format!("{ASSIGNMENT}/problem"), route(M::GET, Problem))
        .route(&format!("{ASSIGNMENT}/submissions"), route(M::POST, Submit))
        .route(&format!("{ASSIGNMENT}/grade"), route(M::GET, Grade))
        .route(
            &format!("{ASSIGNMENT}/learners/{{learner}}/submissions"),
            route(M::GET, History),
        )
        .route(
            &format!("{ASSIGNMENT}/submissions/{{id}}/source"),
            route(M::GET, Source),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON_BYTES))
}

fn route(method: MethodFilter, resource: Resource) -> MethodRouter<WebState> {
    on(
        method,
        move |State(state): State<WebState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(error) => error.into_response(),
            }
        },
    )
}

async fn serve(
    state: WebState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some_and(|value| !valid_escapes(value)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field| {
        params
            .remove(field)
            .filter(|value| valid_id(value, MAX_ID_BYTES))
            .ok_or(StatusCode::BAD_REQUEST)
    };
    if !matches!(
        resource,
        Resource::Classes | Resource::Assignments | Resource::History
    ) && uri.query().is_some()
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    use Resource::*;
    let action = match resource {
        Classes => {
            let query: ClassesQuery = parse_query(uri)?;
            if query.academic_year == Some(0) {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::Classes(query.academic_year)
        }
        Assignments => {
            let page: AssignmentQuery = parse_query(uri)?;
            let limit = pagination_limit(page.limit)?;
            if page
                .after
                .as_deref()
                .is_some_and(|value| !valid_id(value, MAX_ID_BYTES))
            {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::Assignments(take("class")?, page.after, limit)
        }
        _ => {
            let scope = Assignment {
                class: take("class")?,
                id: take("assignment")?,
            };
            let action = match resource {
                Detail => AssignmentAction::Detail,
                Problem => AssignmentAction::Problem,
                Grade => AssignmentAction::Grade,
                Source => AssignmentAction::Source(take("id")?),
                History => {
                    let page: HistoryQuery = parse_query(uri)?;
                    let before = match (page.before_at, page.before_id) {
                        (None, None) => None,
                        (Some(received_at), Some(submission_id))
                            if valid_id(&submission_id, MAX_ID_BYTES) =>
                        {
                            Some(HistoryCursor {
                                received_at,
                                submission_id,
                            })
                        }
                        _ => return Err(StatusCode::BAD_REQUEST),
                    };
                    AssignmentAction::History(
                        take("learner")?,
                        before,
                        pagination_limit(page.limit)?,
                    )
                }
                Submit => {
                    let mut keys = request.headers().get_all("idempotency-key").iter();
                    let key = keys
                        .next()
                        .and_then(|value| value.to_str().ok())
                        .filter(|value| {
                            keys.next().is_none()
                                && (1..=128).contains(&value.len())
                                && value
                                    .bytes()
                                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                        })
                        .ok_or(StatusCode::BAD_REQUEST)?
                        .to_owned();
                    let Json(input) = parse_body::<SubmissionInput>(&state, request).await?;
                    if input.source.len() > MAX_SOURCE_BYTES {
                        return Err(StatusCode::PAYLOAD_TOO_LARGE);
                    }
                    if input.source.trim().is_empty() {
                        return Err(StatusCode::BAD_REQUEST);
                    }
                    AssignmentAction::Submit(key, input)
                }
                Classes | Assignments => unreachable!(),
            };
            Action::Assignment(scope, action)
        }
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

pub(super) fn valid_escapes(value: &str) -> bool {
    value.bytes().enumerate().all(|(index, byte)| {
        byte != b'%'
            || value
                .as_bytes()
                .get(index + 1..index + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    }) && percent_decode_str(value).decode_utf8().is_ok()
}

pub(super) fn valid_id(value: &str, max: usize) -> bool {
    value.len() <= max && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn pagination_limit(limit: Option<u16>) -> HttpResult<u16> {
    let limit = limit.unwrap_or(20);
    (1..=100)
        .contains(&limit)
        .then_some(limit)
        .ok_or(StatusCode::BAD_REQUEST)
}

fn parse_query<T: DeserializeOwned>(uri: &Uri) -> HttpResult<T> {
    Query::<T>::try_from_uri(uri)
        .map(|Query(query)| query)
        .map_err(|_| StatusCode::BAD_REQUEST)
}

pub(super) async fn parse_body<T: DeserializeOwned>(
    state: &(impl Send + Sync),
    request: Request,
) -> HttpResult<Json<T>> {
    tokio::time::timeout(
        Duration::from_secs(10),
        Json::<T>::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|error| match error.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassesQuery {
    academic_year: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignmentQuery {
    after: Option<String>,
    limit: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryQuery {
    before_at: Option<i64>,
    before_id: Option<String>,
    limit: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmissionInput {
    language: String,
    source: String,
}

enum Action {
    Classes(Option<u32>),
    Assignments(String, Option<String>, u16),
    Assignment(Assignment, AssignmentAction),
}

struct Assignment {
    class: String,
    id: String,
}

enum AssignmentAction {
    Detail,
    Problem,
    Submit(String, SubmissionInput),
    Grade,
    History(String, Option<HistoryCursor>, u16),
    Source(String),
}

pub(super) fn found<T: Serialize>(value: Option<T>) -> Response {
    match value {
        Some(value) => Json(value).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub(super) fn language_disabled() -> Response {
    let mut response = StatusCode::UNPROCESSABLE_ENTITY.into_response();
    response
        .extensions_mut()
        .insert(ErrorCode("language_disabled"));
    response
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal) -> Result<Response> {
        Ok(match self {
            Self::Classes(year) => {
                Json(json!({ "classes": store.my_classes(actor, year)? })).into_response()
            }
            Self::Assignments(class, after, limit) => {
                let page = store.my_assignments(actor, &class, after.as_deref(), limit)?;
                if page.assignments.is_empty()
                    && !store
                        .my_classes(actor, None)?
                        .into_iter()
                        .any(|entry| entry.class_id == class)
                {
                    return Ok(StatusCode::NOT_FOUND.into_response());
                }
                Json(page).into_response()
            }
            Self::Assignment(scope, action) => action.run(store, actor, scope)?,
        })
    }
}

impl AssignmentAction {
    fn run(self, store: &mut Store, actor: &Principal, scope: Assignment) -> Result<Response> {
        let expected_role = match self {
            Self::Submit(..) | Self::Grade => Some(Role::Student),
            Self::Source(..) => Some(Role::Teacher),
            Self::Detail | Self::Problem | Self::History(..) => None,
        };
        if expected_role.is_some_and(|role| role != actor.role()) {
            return Ok(StatusCode::FORBIDDEN.into_response());
        }
        let Assignment { class, id } = scope;
        Ok(match self {
            Self::Detail => found(store.assignment_detail(actor, &class, &id)?),
            Self::Problem => {
                let Some(detail) = store.assignment_detail(actor, &class, &id)? else {
                    return Ok(StatusCode::NOT_FOUND.into_response());
                };
                let context = SubmissionContext::ClassAssignment {
                    class_id: class,
                    assignment_id: id,
                };
                found(store.scoped_problem(actor, &context, &detail.problem_id)?)
            }
            Self::Submit(key, input) => {
                let Some(language) = Language::from_id(input.language.as_str()) else {
                    return Ok(language_disabled());
                };
                match store.submit_assignment(actor, &class, &id, &key, language, &input.source)? {
                    AssignmentReceipt::Queued(id) => {
                        (StatusCode::ACCEPTED, Json(json!({ "submission_id": id }))).into_response()
                    }
                    AssignmentReceipt::NotFound => StatusCode::NOT_FOUND.into_response(),
                    AssignmentReceipt::Conflict => StatusCode::CONFLICT.into_response(),
                    AssignmentReceipt::Invalid => StatusCode::BAD_REQUEST.into_response(),
                    AssignmentReceipt::LanguageDisabled => language_disabled(),
                    AssignmentReceipt::DeadlinePassed => {
                        let mut response = StatusCode::CONFLICT.into_response();
                        response
                            .extensions_mut()
                            .insert(ErrorCode("deadline_passed"));
                        response
                    }
                }
            }
            Self::Grade => found(store.my_assignment_grade(actor, &class, &id)?),
            Self::History(learner, before, limit) => found(store.assignment_submission_history(
                actor,
                &class,
                &id,
                &learner,
                before.as_ref(),
                limit,
            )?),
            Self::Source(submission) => {
                found(store.assignment_submission_source(actor, &class, &id, &submission)?)
            }
        })
    }
}
