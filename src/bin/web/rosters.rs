use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Request, State},
    http::{Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    identity::{Principal, Role},
    roster::{ClassLabel, ClassRoster, Grade, RosterError, RosterScope, RosterSnapshot},
    runtime::{
        store::{BatchAccountInput, SchoolRosterError, Store},
        Result,
    },
};
use serde::{Deserialize, Serialize};

use super::{api_errors::ErrorCode, browser, feature_service::FeatureState, operations, WebState};

pub(super) const MAX_JSON: usize = 2 * 1024 * 1024;
type HttpResult<T> = std::result::Result<T, StatusCode>;
type ScopePath = std::result::Result<Path<(String, String, String)>, PathRejection>;

#[derive(Clone, Copy)]
enum Operation {
    Snapshot,
    Regroup,
    Promote,
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route(
            "/v2/schools/{school_id}/accounts/batch-import",
            axum::routing::post(school_batch_import_students),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON))
}

pub(super) fn teaching_routes() -> Router<FeatureState> {
    use MethodFilter as M;
    Router::new()
        .route(
            "/v2/schools/{school_id}/rosters/{academic_year}/{grade}",
            route(M::GET.or(M::POST), Operation::Snapshot),
        )
        .route(
            "/v2/schools/{school_id}/rosters/{academic_year}/{grade}/regroup",
            route(M::POST, Operation::Regroup),
        )
        .route(
            "/v2/schools/{school_id}/rosters/{academic_year}/{grade}/promote",
            route(M::POST, Operation::Promote),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON))
}

async fn school_batch_import_students(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if request.uri().query().is_some() || !super::personal::valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(school_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if school_id.trim().is_empty()
        || school_id.len() > 128
        || school_id.chars().any(char::is_control)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let input =
        operations::body_with_limit::<operations::BatchImportBody>(request, 256 * 1024).await?;
    let items: Vec<BatchAccountInput> = input
        .accounts
        .iter()
        .map(|entry| BatchAccountInput {
            id: entry.id.clone(),
            password: entry.password.clone(),
            role: Some(Role::Student),
        })
        .collect();
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .batch_import_accounts(actor, Some(&school_id), &items)
                .map(|report| Json(report).into_response());
            operations::operation_response(result)
        })
        .await
}

fn route(methods: MethodFilter, operation: Operation) -> MethodRouter<FeatureState> {
    on(
        methods,
        move |State(state): State<FeatureState>, path: ScopePath, request: Request| async move {
            serve(state, operation, path, request).await.into_response()
        },
    )
}

async fn serve(
    state: FeatureState,
    operation: Operation,
    path: ScopePath,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if request.uri().query().is_some() || !super::personal::valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path((school_id, year, grade)) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    let scope = parse_scope(school_id, &year, &grade)?;
    let action = match operation {
        Operation::Snapshot if request.method() != Method::POST => Action::Read,
        Operation::Snapshot => Action::Initialize(classes(&state, request).await?),
        Operation::Regroup => Action::Regroup(classes(&state, request).await?),
        Operation::Promote => Action::Promote(
            body::<PromotionInput>(&state, request)
                .await?
                .assignments()?,
        ),
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor, &scope))
        .await
}

fn parse_scope(school_id: String, year: &str, grade: &str) -> HttpResult<RosterScope> {
    let invalid = StatusCode::BAD_REQUEST;
    if !valid_id(&school_id) || school_id.len() > 4096 {
        return Err(invalid);
    }
    let academic_year = year
        .parse::<u32>()
        .ok()
        .filter(|number| *number > 0 && number.to_string() == year)
        .ok_or(invalid)?;
    let grade = grade
        .parse::<u8>()
        .ok()
        .filter(|number| number.to_string() == grade)
        .and_then(|number| Grade::try_from(number).ok())
        .ok_or(invalid)?;
    Ok(RosterScope {
        school_id,
        academic_year,
        grade,
    })
}

fn valid_id(id: &str) -> bool {
    id.len() <= 4096 && !id.trim().is_empty() && !id.chars().any(char::is_control)
}

async fn body<T: serde::de::DeserializeOwned>(
    state: &FeatureState,
    request: Request,
) -> HttpResult<T> {
    tokio::time::timeout(
        Duration::from_secs(10),
        Json::<T>::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map(|Json(value)| value)
    .map_err(|error| match error.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })
}

async fn classes(state: &FeatureState, request: Request) -> HttpResult<Vec<ClassRoster>> {
    body::<ClassesInput>(state, request)
        .await?
        .classes
        .into_iter()
        .map(|class| {
            if !class
                .students
                .iter()
                .chain(&class.teachers)
                .all(|id| valid_id(id))
            {
                return Err(StatusCode::BAD_REQUEST);
            }
            Ok(ClassRoster {
                label: class.label.parse().map_err(|_| StatusCode::BAD_REQUEST)?,
                students: class.students,
                teachers: class.teachers,
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassesInput {
    classes: Vec<ClassInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassInput {
    label: String,
    students: Vec<String>,
    teachers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PromotionInput {
    teachers: Vec<ClassTeacherInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassTeacherInput {
    label: String,
    teachers: Vec<String>,
}

impl PromotionInput {
    fn assignments(self) -> HttpResult<BTreeMap<ClassLabel, BTreeSet<String>>> {
        let invalid = StatusCode::BAD_REQUEST;
        let mut assignments = BTreeMap::new();
        for ClassTeacherInput { label, teachers } in self.teachers {
            let label = label.parse().map_err(|_| invalid)?;
            if !teachers.iter().all(|id| valid_id(id)) {
                return Err(invalid);
            }
            let count = teachers.len();
            let teachers = teachers.into_iter().collect::<BTreeSet<_>>();
            if teachers.len() != count || assignments.insert(label, teachers).is_some() {
                return Err(invalid);
            }
        }
        Ok(assignments)
    }
}

enum Action {
    Read,
    Initialize(Vec<ClassRoster>),
    Regroup(Vec<ClassRoster>),
    Promote(BTreeMap<ClassLabel, BTreeSet<String>>),
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal, scope: &RosterScope) -> Result<Response> {
        if actor.role() != Role::Teacher {
            return Ok(StatusCode::FORBIDDEN.into_response());
        }
        let snapshot = match self {
            Self::Read => store.roster_snapshot(actor, scope),
            Self::Initialize(classes) => store.initialize_roster(actor, scope, classes).map(Some),
            Self::Regroup(classes) => store.regroup_roster(actor, scope, classes).map(Some),
            Self::Promote(teachers) => store.promote_roster(actor, scope, teachers).map(Some),
        };
        Ok(match snapshot {
            Ok(Some(snapshot)) => Json(RosterResponse::from(snapshot)).into_response(),
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(error) => {
                let Some(error_kind) = error.downcast_ref::<SchoolRosterError>() else {
                    return Err(error);
                };
                let (status, code) = match error_kind {
                    SchoolRosterError::AccessDenied => (StatusCode::FORBIDDEN, None),
                    SchoolRosterError::Publication(RosterError::MissingSource) => (
                        StatusCode::NOT_FOUND,
                        Some(ErrorCode("roster_source_missing")),
                    ),
                    SchoolRosterError::Publication(RosterError::PublishedConflict) => (
                        StatusCode::CONFLICT,
                        Some(ErrorCode("roster_already_published")),
                    ),
                    SchoolRosterError::Publication(RosterError::TransitionRequired) => (
                        StatusCode::CONFLICT,
                        Some(ErrorCode("roster_transition_required")),
                    ),
                    SchoolRosterError::Publication(RosterError::StudentInAnotherGrade(_)) => (
                        StatusCode::CONFLICT,
                        Some(ErrorCode("roster_student_in_other_grade")),
                    ),
                    SchoolRosterError::Publication(RosterError::InvalidClassLabel(_)) => (
                        StatusCode::BAD_REQUEST,
                        Some(ErrorCode("roster_invalid_class_label")),
                    ),
                    SchoolRosterError::Publication(RosterError::InvalidTransition) => (
                        StatusCode::BAD_REQUEST,
                        Some(ErrorCode("roster_invalid_transition")),
                    ),
                    SchoolRosterError::Publication(RosterError::DuplicateStudent(_)) => (
                        StatusCode::BAD_REQUEST,
                        Some(ErrorCode("roster_duplicate_student")),
                    ),
                    SchoolRosterError::Publication(RosterError::DuplicateClass(_)) => (
                        StatusCode::BAD_REQUEST,
                        Some(ErrorCode("roster_duplicate_class")),
                    ),
                    SchoolRosterError::InvalidMembers => (
                        StatusCode::BAD_REQUEST,
                        Some(ErrorCode("roster_invalid_members")),
                    ),
                    SchoolRosterError::Publication(_) => (
                        StatusCode::BAD_REQUEST,
                        Some(ErrorCode("roster_validation_failed")),
                    ),
                };
                let mut resp = status.into_response();
                if let Some(c) = code {
                    resp.extensions_mut().insert(c);
                }
                resp
            }
        })
    }
}

#[derive(Serialize)]
struct RosterResponse {
    school_id: String,
    academic_year: u32,
    grade: u8,
    classes: Vec<ClassResponse>,
}

#[derive(Serialize)]
struct ClassResponse {
    class_id: String,
    label: String,
    students: BTreeSet<String>,
    teachers: BTreeSet<String>,
}

impl From<RosterSnapshot> for RosterResponse {
    fn from(snapshot: RosterSnapshot) -> Self {
        let scope = snapshot.scope();
        Self {
            school_id: scope.school_id.clone(),
            academic_year: scope.academic_year,
            grade: scope.grade.number(),
            classes: snapshot
                .classes()
                .iter()
                .map(|(&label, membership)| ClassResponse {
                    class_id: snapshot.class_id(label).expect("label from snapshot"),
                    label: label.to_string(),
                    students: membership.students.clone(),
                    teachers: membership.teachers.clone(),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn promotion_preserves_an_empty_teacher_list_and_rejects_repeated_entries() {
        let decode = |rows| {
            serde_json::from_value::<PromotionInput>(json!({ "teachers": rows }))
                .unwrap()
                .assignments()
        };
        assert_eq!(
            decode(json!([{ "label": "B1", "teachers": [] }])),
            Ok(BTreeMap::from([(ClassLabel::Academic(1), BTreeSet::new())]))
        );
        assert_eq!(
            decode(json!([
                { "label": "B1", "teachers": ["t1"] },
                { "label": "B1", "teachers": ["t2"] }
            ])),
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            decode(json!([{ "label": "B1", "teachers": ["t1", "t1"] }])),
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            decode(json!([{ "label": "B01", "teachers": [] }])),
            Err(StatusCode::BAD_REQUEST)
        );
    }
}
