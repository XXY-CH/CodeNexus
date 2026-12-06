use std::collections::{BTreeMap, HashMap};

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
        store::{AssignmentPublishError, HomeworkDefinition, LearnerAssignmentReport, Store},
        Result,
    },
};
use serde::Serialize;
use serde_json::json;

use super::{
    browser,
    teaching::{found, parse_body, valid_escapes, valid_id, MAX_ID_BYTES},
    WebState,
};

const HOMEWORK: &str = "/v2/classes/{class}/homework";
const DETAIL: &str = "/v2/classes/{class}/homework/{homework}";

#[derive(Clone, Copy)]
enum Resource {
    List,
    Detail,
    Draft,
    Publish,
    Grade,
    Report,
}

pub(super) fn router() -> Router<WebState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route(HOMEWORK, route(M::GET, List))
        .route(DETAIL, route(M::GET, Detail).merge(route(M::PUT, Draft)))
        .route(&format!("{DETAIL}/publish"), route(M::POST, Publish))
        .route(&format!("{DETAIL}/grade"), route(M::GET, Grade))
        .route(&format!("{DETAIL}/report"), route(M::GET, Report))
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
    let action = if matches!(resource, Resource::List) {
        Action::List
    } else {
        let id = take("homework")?;
        match resource {
            Resource::Detail => Action::Detail(id),
            Resource::Draft => {
                let Json(input) = parse_body::<HomeworkDefinition>(&state, request).await?;
                Action::Draft(id, input)
            }
            Resource::Publish => Action::Publish(id),
            Resource::Grade => Action::Grade(id),
            Resource::Report => Action::Report(id),
            Resource::List => unreachable!(),
        }
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor, &class))
        .await
}

enum Action {
    List,
    Detail(String),
    Draft(String, HomeworkDefinition),
    Publish(String),
    Grade(String),
    Report(String),
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal, class: &str) -> Result<Response> {
        let expected_role = match self {
            Self::Draft(..) | Self::Publish(..) | Self::Report(..) => Some(Role::Teacher),
            Self::Grade(..) => Some(Role::Student),
            Self::List | Self::Detail(..) => None,
        };
        if expected_role.is_some_and(|role| role != actor.role()) {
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
            Self::Draft(id, input) => write_response(store.save_homework_draft(actor, class, &id, &input))?,
            Self::Publish(id) => write_response(store.publish_homework(actor, class, &id))?,
            Self::Grade(id) => found(store.my_homework_grades(actor, class, &id)?.map(|questions| {
                let mut totals = GradeTotals::default();
                for grade in &questions {
                    totals.add(grade);
                }
                json!({ "questions": questions, "totals": totals })
            })),
            Self::Report(id) => found(store.homework_report(actor, class, &id)?.map(|questions| {
                let mut totals = BTreeMap::<&str, GradeTotals>::new();
                for question in &questions {
                    for grade in &question.learners {
                        totals.entry(&grade.learner_id).or_default().add(grade);
                    }
                }
                let learners: Vec<_> = totals
                    .into_iter()
                    .map(|(learner_id, totals)| json!({ "learner_id": learner_id, "totals": totals }))
                    .collect();
                json!({ "questions": questions, "learners": learners })
            })),
        })
    }
}

fn write_response(value: Result<impl Serialize>) -> Result<Response> {
    Ok(match value {
        Ok(value) => Json(value).into_response(),
        Err(error) => {
            let status = match error.downcast_ref::<AssignmentPublishError>() {
                Some(
                    AssignmentPublishError::ClassNotFound | AssignmentPublishError::ProblemNotFound,
                ) => StatusCode::NOT_FOUND,
                Some(AssignmentPublishError::Invalid) => StatusCode::BAD_REQUEST,
                Some(AssignmentPublishError::Conflict) => StatusCode::CONFLICT,
                None => return Err(error),
            };
            status.into_response()
        }
    })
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
