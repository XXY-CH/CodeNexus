use std::{collections::HashMap, time::Duration};

use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRef, FromRequest, Path, Query, Request,
        State,
    },
    http::{header, StatusCode, Uri},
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
        store::{
            AssignmentDefinition, AssignmentPublishError, AssignmentReceipt, HistoryCursor, Store,
        },
        Result,
    },
};
use percent_encoding::percent_decode_str;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::json;

use super::{api_errors::ErrorCode, browser, feature_service::FeatureState, WebState};

const ASSIGNMENTS: &str = "/v2/classes/{class}/assignments";
const ASSIGNMENT: &str = "/v2/classes/{class}/assignments/{assignment}";
pub(super) const MAX_ID_BYTES: usize = 4096;
const MAX_PUBLISH_ID_BYTES: usize = 256;
const MAX_JSON_BYTES: usize = MAX_SOURCE_BYTES * 6 + 4096;

type HttpResult<T> = std::result::Result<T, StatusCode>;

#[derive(Clone, Copy)]
enum Resource {
    Classes,
    Assignments,
    Publish,
    Detail,
    Problem,
    Submit,
    Grade,
    Report,
    Csv,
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

pub(super) fn teaching_routes() -> Router<FeatureState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route(ASSIGNMENTS, route(M::POST, Publish))
        .route(&format!("{ASSIGNMENT}/report"), route(M::GET, Report))
        .route(&format!("{ASSIGNMENT}/report.csv"), route(M::GET, Csv))
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON_BYTES))
}

fn route<S>(method: MethodFilter, resource: Resource) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
    FeatureState: FromRef<S>,
{
    on(
        method,
        move |State(state): State<FeatureState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(error) => error.into_response(),
            }
        },
    )
}

async fn serve(
    state: FeatureState,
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
        Publish => {
            let class = take("class")?;
            let Json(input) = parse_body::<PublishInput>(&state, request).await?;
            if [&input.assignment_id, &input.problem_id, &input.revision]
                .into_iter()
                .any(|value| !valid_id(value, MAX_PUBLISH_ID_BYTES))
                || !(0..=253_402_300_799).contains(&input.deadline)
            {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::Publish(class, input)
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
                Report => AssignmentAction::Report,
                Csv => AssignmentAction::Csv,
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
                Classes | Assignments | Publish => unreachable!(),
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
struct PublishInput {
    assignment_id: String,
    problem_id: String,
    revision: String,
    deadline: i64,
    #[serde(default)]
    target_tiers: Option<Vec<String>>,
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
    Publish(String, PublishInput),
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
    Report,
    Csv,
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
            Self::Publish(class, input) => {
                if actor.role() != Role::Teacher {
                    return Ok(StatusCode::FORBIDDEN.into_response());
                }
                let assignment = AssignmentDefinition {
                    assignment_id: &input.assignment_id,
                    problem_id: &input.problem_id,
                    revision: &input.revision,
                    deadline: input.deadline,
                };
                match store.publish_roster_assignment_in_class_with_tiers(
                    actor,
                    &class,
                    assignment,
                    input.target_tiers.as_deref(),
                ) {
                    Ok(detail) => (StatusCode::CREATED, Json(detail)).into_response(),
                    Err(error) => {
                        let status = match error.downcast_ref::<AssignmentPublishError>() {
                            Some(
                                AssignmentPublishError::ClassNotFound
                                | AssignmentPublishError::ProblemNotFound,
                            ) => StatusCode::NOT_FOUND,
                            Some(AssignmentPublishError::Conflict) => StatusCode::CONFLICT,
                            Some(AssignmentPublishError::Invalid) => StatusCode::BAD_REQUEST,
                            None => return Err(error),
                        };
                        status.into_response()
                    }
                }
            }
            Self::Assignment(scope, action) => action.run(store, actor, scope)?,
        })
    }
}

impl AssignmentAction {
    fn run(self, store: &mut Store, actor: &Principal, scope: Assignment) -> Result<Response> {
        let expected_role = match self {
            Self::Submit(..) | Self::Grade => Some(Role::Student),
            Self::Report | Self::Csv | Self::Source(..) => Some(Role::Teacher),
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
            Self::Report => found(store.assignment_report(actor, &class, &id)?),
            Self::Csv => match store.export_assignment_grades_csv(actor, &class, Some(&id))? {
                Some(csv) => (
                    [
                        (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                        (
                            header::CONTENT_DISPOSITION,
                            "attachment; filename=\"assignment-grades.csv\"",
                        ),
                    ],
                    harden_csv_formula_cells(&csv),
                )
                    .into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            },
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

/// Defense-in-depth CSV formula injection guard at the HTTP export boundary.
/// Preserves RFC-4180 quoting and already-escaped (`'`) cells while neutralizing
/// any cell starting with spreadsheet formula triggers (`=`, `+`, `-`, `@`, `|`, `\t`, `\r`, `\n`).
fn harden_csv_formula_cells(csv: &str) -> String {
    let mut out = String::with_capacity(csv.len());
    let bytes = csv.as_bytes();
    let mut i = 0;
    let mut row = 0usize;
    while i < bytes.len() {
        let mut col = 0usize;
        loop {
            if col > 0 {
                out.push(',');
            }
            if i < bytes.len() && bytes[i] == b'"' {
                i += 1;
                let mut raw = String::new();
                while i < bytes.len() {
                    if bytes[i] == b'"' {
                        if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                            raw.push('"');
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    } else {
                        let ch = csv[i..].chars().next().unwrap();
                        raw.push(ch);
                        i += ch.len_utf8();
                    }
                }
                out.push('"');
                if row > 0 && needs_csv_formula_prefix(&raw, true) {
                    out.push('\'');
                }
                for ch in raw.chars() {
                    if ch == '"' {
                        out.push('"');
                    }
                    out.push(ch);
                }
                out.push('"');
            } else {
                let start = i;
                while i < bytes.len() && !matches!(bytes[i], b',' | b'\r' | b'\n') {
                    i += 1;
                }
                let cell = &csv[start..i];
                if row > 0 && needs_csv_formula_prefix(cell, false) {
                    out.push('"');
                    out.push('\'');
                    for ch in cell.chars() {
                        if ch == '"' {
                            out.push('"');
                        }
                        out.push(ch);
                    }
                    out.push('"');
                } else {
                    out.push_str(cell);
                }
            }
            col += 1;
            if i < bytes.len() && bytes[i] == b',' {
                i += 1;
            } else {
                break;
            }
        }
        if i < bytes.len() && bytes[i] == b'\r' {
            out.push('\r');
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'\n' {
            out.push('\n');
            i += 1;
        }
        row += 1;
    }
    out
}

fn needs_csv_formula_prefix(cell: &str, quoted: bool) -> bool {
    if cell.is_empty() || cell.starts_with('\'') {
        return false;
    }
    if !quoted
        && cell
            .strip_prefix('-')
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    cell.trim_start().starts_with(['=', '+', '-', '@', '|']) || cell.starts_with(['\t', '\r', '\n'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_formula_hardening_escapes_triggers_and_is_idempotent() {
        let input = concat!(
            "class_id,learner_id,deadline,score\r\n",
            "\"c1\",\"'=absent,\"\"csv\"\"\",100,0\r\n",
            "\"c1\",\"|cmd\",-50,+1+1\r\n",
            "\"c1\",\"  @SUM(A1)\",0,\t=1\r\n",
        );
        let hardened = harden_csv_formula_cells(input);
        assert_eq!(
            hardened,
            concat!(
                "class_id,learner_id,deadline,score\r\n",
                "\"c1\",\"'=absent,\"\"csv\"\"\",100,0\r\n",
                "\"c1\",\"'|cmd\",-50,\"'+1+1\"\r\n",
                "\"c1\",\"'  @SUM(A1)\",0,\"'\t=1\"\r\n",
            )
        );
        // Running twice must not double-escape already neutralized cells.
        assert_eq!(harden_csv_formula_cells(&hardened), hardened);
    }
}
