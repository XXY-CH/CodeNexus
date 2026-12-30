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
    identity::Principal,
    runtime::{
        service::{
            authenticated_token, no_store, parse_json_body, valid_escapes, valid_id, ErrorCode,
            MAX_ID_BYTES,
        },
        Result,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::TeachingState;
use crate::store::{BatchWorkflowAction, TeachingStore, TeachingWorkflowError};

const ASSIGNMENT: &str = "/v2/classes/{class}/assignments/{assignment}";

#[derive(Clone, Copy)]
enum Resource {
    Workflow,
    WorkflowBatch,
    AnnotationsList,
    AnnotationsCreate,
    AnnotationsDelete,
    RevisionRequest,
    RevisionReview,
    ExtensionPut,
    ExtensionDelete,
    AppealsList,
    AppealsCreate,
    AppealsResolve,
    TiersList,
    TiersPut,
}

pub(super) fn router() -> Router<TeachingState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route(&format!("{ASSIGNMENT}/workflow"), route(M::GET, Workflow))
        .route(
            &format!("{ASSIGNMENT}/workflow/batch"),
            route(M::POST, WorkflowBatch),
        )
        .route(
            &format!("{ASSIGNMENT}/submissions/{{submission}}/annotations"),
            route(M::GET, AnnotationsList).merge(route(M::POST, AnnotationsCreate)),
        )
        .route(
            &format!("{ASSIGNMENT}/annotations/{{annotation_id}}"),
            route(M::DELETE, AnnotationsDelete),
        )
        .route(
            &format!("{ASSIGNMENT}/learners/{{learner}}/revision-request"),
            route(M::POST, RevisionRequest),
        )
        .route(
            &format!("{ASSIGNMENT}/learners/{{learner}}/revision-review"),
            route(M::POST, RevisionReview),
        )
        .route(
            &format!("{ASSIGNMENT}/learners/{{learner}}/extension"),
            route(M::PUT, ExtensionPut).merge(route(M::DELETE, ExtensionDelete)),
        )
        .route(
            &format!("{ASSIGNMENT}/appeals"),
            route(M::GET, AppealsList).merge(route(M::POST, AppealsCreate)),
        )
        .route(
            &format!("{ASSIGNMENT}/appeals/{{appeal_id}}/resolve"),
            route(M::POST, AppealsResolve),
        )
        .route(
            "/v2/classes/{class}/tiers",
            route(M::GET, TiersList).merge(route(M::PUT, TiersPut)),
        )
        .route_layer(middleware::from_fn(no_store))
        .layer(DefaultBodyLimit::max(64 * 1024))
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationInput {
    line_number: i32,
    body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionRequestInput {
    #[serde(default)]
    teacher_note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionReviewInput {
    approved: bool,
    #[serde(default)]
    teacher_note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtensionInput {
    extended_deadline: i64,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppealCreateInput {
    #[serde(default)]
    submission_id: Option<String>,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppealResolveInput {
    approved: bool,
    #[serde(default)]
    override_score_bp: Option<u16>,
    teacher_reply: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TierEntryInput {
    learner_id: String,
    tier: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TiersUpdateInput {
    tiers: Vec<TierEntryInput>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum BatchWorkflowInput {
    RequestRevision {
        learner_ids: Vec<String>,
        #[serde(default)]
        teacher_note: String,
    },
    SetExtension {
        learner_ids: Vec<String>,
        extended_deadline: i64,
        #[serde(default)]
        reason: String,
    },
}

enum Action {
    Workflow {
        class: String,
        assignment: String,
    },
    WorkflowBatch {
        class: String,
        assignment: String,
        input: BatchWorkflowInput,
    },
    AnnotationsList {
        class: String,
        assignment: String,
        submission: String,
    },
    AnnotationsCreate {
        class: String,
        assignment: String,
        submission: String,
        input: AnnotationInput,
    },
    AnnotationsDelete {
        class: String,
        assignment: String,
        annotation_id: i64,
    },
    RevisionRequest {
        class: String,
        assignment: String,
        learner: String,
        input: RevisionRequestInput,
    },
    RevisionReview {
        class: String,
        assignment: String,
        learner: String,
        input: RevisionReviewInput,
    },
    ExtensionPut {
        class: String,
        assignment: String,
        learner: String,
        input: ExtensionInput,
    },
    ExtensionDelete {
        class: String,
        assignment: String,
        learner: String,
    },
    AppealsList {
        class: String,
        assignment: String,
    },
    AppealsCreate {
        class: String,
        assignment: String,
        input: AppealCreateInput,
    },
    AppealsResolve {
        class: String,
        assignment: String,
        appeal_id: i64,
        input: AppealResolveInput,
    },
    TiersList {
        class: String,
    },
    TiersPut {
        class: String,
        input: TiersUpdateInput,
    },
}

fn workflow_response<T: IntoResponse>(result: Result<T>) -> Result<Response> {
    match result {
        Ok(value) => Ok(value.into_response()),
        Err(error) => {
            if let Some(wf) = error.downcast_ref::<TeachingWorkflowError>() {
                let mut resp = match wf {
                    TeachingWorkflowError::Forbidden => StatusCode::FORBIDDEN.into_response(),
                    TeachingWorkflowError::NotFound => StatusCode::NOT_FOUND.into_response(),
                    TeachingWorkflowError::InvalidInput(code) => {
                        let mut r = StatusCode::BAD_REQUEST.into_response();
                        r.extensions_mut().insert(ErrorCode(code));
                        r
                    }
                };
                if matches!(wf, TeachingWorkflowError::Forbidden) {
                    resp.extensions_mut().insert(ErrorCode("forbidden"));
                }
                return Ok(resp);
            }
            Err(error)
        }
    }
}

async fn serve(
    state: TeachingState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = authenticated_token(request.headers(), &state.origin, request.method())?.to_owned();
    if request.uri().query().is_some() || !valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field: &str, max: usize| {
        params
            .remove(field)
            .filter(|value| valid_id(value, max))
            .ok_or(StatusCode::BAD_REQUEST)
    };
    let class = take("class", MAX_ID_BYTES)?;

    use Resource::*;
    let action = match resource {
        TiersList => Action::TiersList { class },
        TiersPut => Action::TiersPut {
            class,
            input: parse_json_body(&state, request).await?,
        },
        _ => {
            let assignment = take("assignment", MAX_ID_BYTES)?;
            match resource {
                Workflow => Action::Workflow { class, assignment },
                WorkflowBatch => Action::WorkflowBatch {
                    class,
                    assignment,
                    input: parse_json_body(&state, request).await?,
                },
                AnnotationsList => Action::AnnotationsList {
                    class,
                    assignment,
                    submission: take("submission", 256)?,
                },
                AnnotationsCreate => {
                    let submission = take("submission", 256)?;
                    Action::AnnotationsCreate {
                        class,
                        assignment,
                        submission,
                        input: parse_json_body(&state, request).await?,
                    }
                }
                AnnotationsDelete => {
                    let annotation_id = take("annotation_id", 32)?
                        .parse::<i64>()
                        .map_err(|_| StatusCode::BAD_REQUEST)?;
                    Action::AnnotationsDelete {
                        class,
                        assignment,
                        annotation_id,
                    }
                }
                RevisionRequest => {
                    let learner = take("learner", 256)?;
                    Action::RevisionRequest {
                        class,
                        assignment,
                        learner,
                        input: parse_json_body(&state, request).await?,
                    }
                }
                RevisionReview => {
                    let learner = take("learner", 256)?;
                    Action::RevisionReview {
                        class,
                        assignment,
                        learner,
                        input: parse_json_body(&state, request).await?,
                    }
                }
                ExtensionPut => {
                    let learner = take("learner", 256)?;
                    Action::ExtensionPut {
                        class,
                        assignment,
                        learner,
                        input: parse_json_body(&state, request).await?,
                    }
                }
                ExtensionDelete => Action::ExtensionDelete {
                    class,
                    assignment,
                    learner: take("learner", 256)?,
                },
                AppealsList => Action::AppealsList { class, assignment },
                AppealsCreate => Action::AppealsCreate {
                    class,
                    assignment,
                    input: parse_json_body(&state, request).await?,
                },
                AppealsResolve => {
                    let appeal_id = take("appeal_id", 32)?
                        .parse::<i64>()
                        .map_err(|_| StatusCode::BAD_REQUEST)?;
                    Action::AppealsResolve {
                        class,
                        assignment,
                        appeal_id,
                        input: parse_json_body(&state, request).await?,
                    }
                }
                TiersList | TiersPut => unreachable!(),
            }
        }
    };

    state
        .pool
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

impl Action {
    fn run(self, store: &mut TeachingStore, actor: &Principal) -> Result<Response> {
        match self {
            Self::Workflow { class, assignment } => Ok(found(store.assignment_workflow_summary(
                actor,
                &class,
                &assignment,
            )?)),
            Self::WorkflowBatch {
                class,
                assignment,
                input,
            } => {
                let (learner_ids, action) = match input {
                    BatchWorkflowInput::RequestRevision {
                        learner_ids,
                        teacher_note,
                    } => (
                        learner_ids,
                        BatchWorkflowAction::RequestRevision { teacher_note },
                    ),
                    BatchWorkflowInput::SetExtension {
                        learner_ids,
                        extended_deadline,
                        reason,
                    } => (
                        learner_ids,
                        BatchWorkflowAction::SetExtension {
                            extended_deadline,
                            reason,
                        },
                    ),
                };
                workflow_response(
                    store
                        .batch_assignment_workflow(actor, &class, &assignment, action, &learner_ids)
                        .map(Json),
                )
            }
            Self::AnnotationsList {
                class,
                assignment,
                submission,
            } => Ok(found(
                store
                    .list_code_annotations(actor, &class, &assignment, &submission)?
                    .map(|annotations| json!({ "annotations": annotations })),
            )),
            Self::AnnotationsCreate {
                class,
                assignment,
                submission,
                input,
            } => workflow_response(
                store
                    .create_code_annotation(
                        actor,
                        &class,
                        &assignment,
                        &submission,
                        input.line_number,
                        &input.body,
                    )
                    .map(|ann| (StatusCode::CREATED, Json(ann))),
            ),
            Self::AnnotationsDelete {
                class,
                assignment,
                annotation_id,
            } => workflow_response(
                store
                    .delete_code_annotation(actor, &class, &assignment, annotation_id)
                    .map(|deleted| {
                        if deleted {
                            StatusCode::NO_CONTENT
                        } else {
                            StatusCode::NOT_FOUND
                        }
                    }),
            ),
            Self::RevisionRequest {
                class,
                assignment,
                learner,
                input,
            } => workflow_response(
                store
                    .request_assignment_revision(
                        actor,
                        &class,
                        &assignment,
                        &learner,
                        &input.teacher_note,
                    )
                    .map(Json),
            ),
            Self::RevisionReview {
                class,
                assignment,
                learner,
                input,
            } => workflow_response(
                store
                    .review_assignment_revision(
                        actor,
                        &class,
                        &assignment,
                        &learner,
                        input.approved,
                        &input.teacher_note,
                    )
                    .map(Json),
            ),
            Self::ExtensionPut {
                class,
                assignment,
                learner,
                input,
            } => workflow_response(
                store
                    .set_assignment_extension(
                        actor,
                        &class,
                        &assignment,
                        &learner,
                        input.extended_deadline,
                        &input.reason,
                    )
                    .map(Json),
            ),
            Self::ExtensionDelete {
                class,
                assignment,
                learner,
            } => workflow_response(
                store
                    .delete_assignment_extension(actor, &class, &assignment, &learner)
                    .map(|deleted| {
                        if deleted {
                            StatusCode::NO_CONTENT
                        } else {
                            StatusCode::NOT_FOUND
                        }
                    }),
            ),
            Self::AppealsList { class, assignment } => Ok(found(
                store
                    .list_grade_appeals(actor, &class, &assignment)?
                    .map(|appeals| json!({ "appeals": appeals })),
            )),
            Self::AppealsCreate {
                class,
                assignment,
                input,
            } => workflow_response(
                store
                    .create_grade_appeal(
                        actor,
                        &class,
                        &assignment,
                        input.submission_id.as_deref(),
                        &input.reason,
                    )
                    .map(|appeal| (StatusCode::CREATED, Json(appeal))),
            ),
            Self::AppealsResolve {
                class,
                assignment,
                appeal_id,
                input,
            } => workflow_response(
                store
                    .resolve_grade_appeal(
                        actor,
                        &class,
                        &assignment,
                        appeal_id,
                        input.approved,
                        input.override_score_bp,
                        &input.teacher_reply,
                    )
                    .map(Json),
            ),
            Self::TiersList { class } => Ok(found(
                store
                    .list_class_tiers(actor, &class)?
                    .map(|tiers| json!({ "tiers": tiers })),
            )),
            Self::TiersPut { class, input } => {
                let pairs: Vec<(String, String)> = input
                    .tiers
                    .into_iter()
                    .map(|e| (e.learner_id, e.tier))
                    .collect();
                workflow_response(
                    store
                        .set_class_tiers(actor, &class, &pairs)
                        .map(|tiers| Json(json!({ "tiers": tiers }))),
                )
            }
        }
    }
}
