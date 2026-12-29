use std::collections::{BTreeMap, HashMap};

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, FromRef, Path, Request, State},
    http::{header, StatusCode},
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
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    browser,
    feature_service::FeatureState,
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
    Clone,
    Grade,
    Report,
    Csv,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloneHomeworkInput {
    target_class_id: String,
    new_homework_id: String,
    #[serde(default)]
    new_title: Option<String>,
    #[serde(default)]
    new_deadline: Option<i64>,
    #[serde(default)]
    publish_now: bool,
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

pub(super) fn teaching_routes() -> Router<FeatureState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route(DETAIL, route(M::PUT, Draft))
        .route(&format!("{DETAIL}/publish"), route(M::POST, Publish))
        .route(&format!("{DETAIL}/clone"), route(M::POST, Clone))
        .route(&format!("{DETAIL}/report"), route(M::GET, Report))
        .route(&format!("{DETAIL}/report.csv"), route(M::GET, Csv))
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(64 * 1024))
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
                Err(status) => status.into_response(),
            }
        },
    )
}

async fn serve(
    state: FeatureState,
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
            Resource::Clone => {
                let Json(input) = parse_body::<CloneHomeworkInput>(&state, request).await?;
                if !valid_id(&input.target_class_id, MAX_ID_BYTES)
                    || !valid_id(&input.new_homework_id, 128)
                {
                    return Err(StatusCode::BAD_REQUEST);
                }
                Action::Clone(id, input)
            }
            Resource::Grade => Action::Grade(id),
            Resource::Report => Action::Report(id),
            Resource::Csv => Action::Csv(id),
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
    Clone(String, CloneHomeworkInput),
    Grade(String),
    Report(String),
    Csv(String),
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal, class: &str) -> Result<Response> {
        let expected_role = match self {
            Self::Draft(..)
            | Self::Publish(..)
            | Self::Clone(..)
            | Self::Report(..)
            | Self::Csv(..) => Some(Role::Teacher),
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
            Self::Clone(id, input) => write_response(store.clone_homework(
                actor,
                class,
                &id,
                &input.target_class_id,
                &input.new_homework_id,
                input.new_title.as_deref(),
                input.new_deadline,
                input.publish_now,
            ))?,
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
            Self::Csv(id) => match store.homework_report(actor, class, &id)? {
                None => StatusCode::NOT_FOUND.into_response(),
                Some(questions) => {
                    let mut totals = BTreeMap::<String, GradeTotals>::new();
                    let mut per_learner = BTreeMap::<String, Vec<String>>::new();
                    for question in &questions {
                        for grade in &question.learners {
                            totals
                                .entry(grade.learner_id.clone())
                                .or_default()
                                .add(grade);
                        }
                    }
                    let learner_ids: Vec<String> = totals.keys().cloned().collect();
                    for lid in &learner_ids {
                        per_learner.insert(lid.clone(), Vec::with_capacity(questions.len()));
                    }
                    for question in &questions {
                        let by_id: HashMap<&str, &LearnerAssignmentReport> = question
                            .learners
                            .iter()
                            .map(|g| (g.learner_id.as_str(), g))
                            .collect();
                        for lid in &learner_ids {
                            let cell = match by_id.get(lid.as_str()) {
                                Some(g) => {
                                    let on_time = g
                                        .on_time
                                        .as_ref()
                                        .map(|r| r.score_basis_points / 100);
                                    let late = g
                                        .late
                                        .as_ref()
                                        .map(|r| r.score_basis_points / 100);
                                    match (on_time, late) {
                                        (Some(o), Some(l)) if l > o => format!("{o} (late {l})"),
                                        (Some(o), _) => format!("{o}"),
                                        (None, Some(l)) => format!("0 (late {l})"),
                                        (None, None) => "-".to_owned(),
                                    }
                                }
                                None => "-".to_owned(),
                            };
                            per_learner.get_mut(lid).unwrap().push(cell);
                        }
                    }
                    let mut csv = String::from("\u{FEFF}learner_id");
                    for question in &questions {
                        csv.push(',');
                        csv.push_str(&csv_cell(&question.problem_id));
                    }
                    csv.push_str(",on_time_score,late_score,max_score\r\n");
                    for lid in &learner_ids {
                        csv.push_str(&csv_cell(lid));
                        if let Some(cells) = per_learner.get(lid) {
                            for cell in cells {
                                csv.push(',');
                                csv.push_str(&csv_cell(cell));
                            }
                        }
                        let t = &totals[lid];
                        csv.push_str(&format!(
                            ",{},{},{}\r\n",
                            t.on_time_basis_points / 100,
                            t.late_basis_points / 100,
                            t.max_basis_points / 100
                        ));
                    }
                    (
                        [
                            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                            (
                                header::CONTENT_DISPOSITION,
                                "attachment; filename=\"homework-grades.csv\"",
                            ),
                        ],
                        csv,
                    )
                        .into_response()
                }
            },
        })
    }
}

fn csv_cell(raw: &str) -> String {
    let trimmed = raw.trim_start();
    let safe = if trimmed.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{raw}")
    } else {
        raw.to_owned()
    };
    if safe.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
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
