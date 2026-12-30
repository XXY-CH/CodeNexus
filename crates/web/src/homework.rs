//! Read-only student/classroom homework endpoints retained in Core so
//! learners can still view assigned homework and grades when Teaching is down.
//! Homework authoring, publishing, cloning, and teacher reports live in `codenexus-teaching`.

use std::collections::HashMap;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    identity::{Principal, Role},
    runtime::{
        store::{LearnerAssignmentReport, Store},
        Result,
    },
};
use serde::Serialize;
use serde_json::json;

use super::{
    browser,
    teaching::{found, valid_escapes, valid_id, MAX_ID_BYTES},
    WebState,
};

const HOMEWORK: &str = "/v2/classes/{class}/homework";
const DETAIL: &str = "/v2/classes/{class}/homework/{homework}";

#[derive(Clone, Copy)]
enum Resource {
    List,
    Detail,
    Grade,
}

pub(super) fn router() -> Router<WebState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route(HOMEWORK, route(M::GET, List))
        .route(DETAIL, route(M::GET, Detail))
        .route(&format!("{DETAIL}/grade"), route(M::GET, Grade))
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(64 * 1024))
}

fn route(method: MethodFilter, resource: Resource) -> MethodRouter<WebState> {
    on(
        method,
        move |State(state): State<WebState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(status) => status.into_response(),
            }
        },
    )
}

async fn serve(
    state: WebState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if request.uri().query().is_some() || !valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field| {
        params
            .remove(field)
            .filter(|value| valid_id(value, MAX_ID_BYTES))
            .ok_or(StatusCode::BAD_REQUEST)
    };
    let class = take("class")?;
    let action = match resource {
        Resource::List => Action::List,
        Resource::Detail => Action::Detail(take("homework")?),
        Resource::Grade => Action::Grade(take("homework")?),
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor, &class))
        .await
}

enum Action {
    List,
    Detail(String),
    Grade(String),
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal, class: &str) -> Result<Response> {
        if matches!(self, Self::Grade(..)) && actor.role() != Role::Student {
            return Ok(StatusCode::FORBIDDEN.into_response());
        }
        Ok(match self {
            Self::List => {
                if !store
                    .my_classes(actor, None)?
                    .into_iter()
                    .any(|entry| entry.class_id == class)
                {
                    return Ok(StatusCode::NOT_FOUND.into_response());
                }
                Json(json!({ "homework": store.my_homework(actor, class)? })).into_response()
            }
            Self::Detail(id) => found(store.homework(actor, class, &id)?),
            Self::Grade(id) => found(store.my_homework_grades(actor, class, &id)?.map(
                |questions| {
                    let mut totals = GradeTotals::default();
                    for grade in &questions {
                        totals.add(grade);
                    }
                    json!({ "questions": questions, "totals": totals })
                },
            )),
        })
    }
}

#[derive(Default, Serialize)]
struct GradeTotals {
    on_time_basis_points: u32,
    late_basis_points: u32,
    max_basis_points: u32,
}

impl GradeTotals {
    fn add(&mut self, grade: &LearnerAssignmentReport) {
        self.on_time_basis_points += grade
            .on_time
            .as_ref()
            .map_or(0, |row| u32::from(row.score_basis_points));
        self.late_basis_points += grade
            .late
            .as_ref()
            .map_or(0, |row| u32::from(row.score_basis_points));
        self.max_basis_points += 10_000;
    }
}
