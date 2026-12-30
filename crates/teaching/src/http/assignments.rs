use std::collections::HashMap;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::{header, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    ide::MAX_SOURCE_BYTES,
    identity::{Principal, Role},
    runtime::{
        service::{
            authenticated_token, no_store, parse_json_body, valid_escapes, valid_id, MAX_ID_BYTES,
        },
        store::{AssignmentDefinition, AssignmentPublishError},
        Result,
    },
};
use serde::{Deserialize, Serialize};

use super::TeachingState;
use crate::store::TeachingStore;

const ASSIGNMENTS: &str = "/v2/classes/{class}/assignments";
const ASSIGNMENT: &str = "/v2/classes/{class}/assignments/{assignment}";
const MAX_PUBLISH_ID_BYTES: usize = 256;
const MAX_JSON_BYTES: usize = MAX_SOURCE_BYTES * 6 + 4096;

#[derive(Clone, Copy)]
enum Resource {
    Publish,
    Report,
    Csv,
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

pub(super) fn router() -> Router<TeachingState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route(ASSIGNMENTS, route(M::POST, Publish))
        .route(&format!("{ASSIGNMENT}/report"), route(M::GET, Report))
        .route(&format!("{ASSIGNMENT}/report.csv"), route(M::GET, Csv))
        .route_layer(middleware::from_fn(no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON_BYTES))
}

fn route(method: MethodFilter, resource: Resource) -> MethodRouter<TeachingState> {
    on(
        method,
        move |State(state): State<TeachingState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(status) => status.into_response(),
            }
        },
    )
}

fn found<T: Serialize>(value: Option<T>) -> Response {
    match value {
        Some(value) => Json(value).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn serve(
    state: TeachingState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = authenticated_token(request.headers(), &state.origin, request.method())?.to_owned();
    let uri = request.uri();
    if !valid_escapes(uri.path()) || uri.query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field: &str| {
        params
            .remove(field)
            .filter(|value| valid_id(value, MAX_ID_BYTES))
            .ok_or(StatusCode::BAD_REQUEST)
    };
    let class = take("class")?;
    let action = match resource {
        Resource::Publish => {
            let input: PublishInput = parse_json_body(&state, request).await?;
            if !valid_id(&input.assignment_id, MAX_PUBLISH_ID_BYTES)
                || !valid_id(&input.problem_id, MAX_PUBLISH_ID_BYTES)
                || !valid_id(&input.revision, MAX_PUBLISH_ID_BYTES)
            {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::Publish(class, input)
        }
        Resource::Report => Action::Report(class, take("assignment")?),
        Resource::Csv => Action::Csv(class, take("assignment")?),
    };
    state
        .pool
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

enum Action {
    Publish(String, PublishInput),
    Report(String, String),
    Csv(String, String),
}

impl Action {
    fn run(self, store: &mut TeachingStore, actor: &Principal) -> Result<Response> {
        if actor.role() != Role::Teacher {
            return Ok(StatusCode::FORBIDDEN.into_response());
        }
        Ok(match self {
            Self::Publish(class, input) => {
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
            Self::Report(class, id) => found(store.assignment_report(actor, &class, &id)?),
            Self::Csv(class, id) => {
                match store.export_assignment_grades_csv(actor, &class, Some(&id))? {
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
                }
            }
        })
    }
}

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
        assert_eq!(harden_csv_formula_cells(&hardened), hardened);
    }
}
