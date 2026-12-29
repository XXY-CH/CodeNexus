//! Phase B (B1, B2, B4, B5) Axum endpoints: automatic wrong book & spaced-repetition
//! review plan, cross-device cloud code drafts, custom code templates, and knowledge
//! tag mastery graph.

use std::collections::HashMap;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, FromRef, Path, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    identity::Principal,
    runtime::{
        store::{PracticeExperienceError, Store},
        Result,
    },
};
use serde::Deserialize;
use serde_json::json;

use super::{
    api_errors::ErrorCode,
    browser,
    feature_service::FeatureState,
    teaching::{parse_body, valid_escapes, valid_id, MAX_ID_BYTES},
    WebState,
};

#[derive(Clone, Copy)]
enum Resource {
    WrongBookList,
    WrongBookPut,
    WrongBookDelete,
    DraftsList,
    DraftsPut,
    DraftsDelete,
    TemplatesList,
    TemplatesCreate,
    TemplatesPut,
    TemplatesDelete,
    MasteryGet,
}

pub(super) fn router() -> Router<WebState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route(
            "/v2/me/drafts",
            route(M::GET, DraftsList)
                .merge(route(M::PUT, DraftsPut))
                .merge(route(M::DELETE, DraftsDelete)),
        )
        .route(
            "/v2/me/templates",
            route(M::GET, TemplatesList).merge(route(M::POST, TemplatesCreate)),
        )
        .route(
            "/v2/me/templates/{id}",
            route(M::PUT, TemplatesPut).merge(route(M::DELETE, TemplatesDelete)),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(128 * 1024))
}

pub(super) fn learning_routes() -> Router<FeatureState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route("/v2/me/wrong-book", route(M::GET, WrongBookList))
        .route(
            "/v2/me/wrong-book/{problem}",
            route(M::PUT, WrongBookPut).merge(route(M::DELETE, WrongBookDelete)),
        )
        .route("/v2/me/mastery", route(M::GET, MasteryGet))
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(128 * 1024))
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrongBookUpdateInput {
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    action: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftUpsertInput {
    scope_key: String,
    problem_id: String,
    language: String,
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateCreateInput {
    language: String,
    name: String,
    source: String,
    #[serde(default)]
    is_default: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateUpdateInput {
    name: String,
    source: String,
    #[serde(default)]
    is_default: bool,
}

enum Action {
    WrongBookList {
        filter: Option<String>,
    },
    WrongBookPut {
        problem_id: String,
        input: WrongBookUpdateInput,
    },
    WrongBookDelete {
        problem_id: String,
    },
    DraftsList {
        scope_key: Option<String>,
        problem_id: Option<String>,
        language: Option<String>,
    },
    DraftsPut {
        input: DraftUpsertInput,
    },
    DraftsDelete {
        scope_key: String,
        problem_id: String,
        language: String,
    },
    TemplatesList {
        language: Option<String>,
    },
    TemplatesCreate {
        input: TemplateCreateInput,
    },
    TemplatesPut {
        id: i64,
        input: TemplateUpdateInput,
    },
    TemplatesDelete {
        id: i64,
    },
    MasteryGet,
}

fn parse_query_map(
    query: Option<&str>,
) -> std::result::Result<HashMap<String, String>, StatusCode> {
    let mut map = HashMap::new();
    let Some(raw) = query else {
        return Ok(map);
    };
    if raw.len() > 4096 {
        return Err(StatusCode::BAD_REQUEST);
    }
    for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
        let key = k.into_owned();
        if map.insert(key, v.into_owned()).is_some() {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    Ok(map)
}

fn map_experience_result<T: IntoResponse>(result: Result<T>) -> Result<Response> {
    match result {
        Ok(value) => Ok(value.into_response()),
        Err(error) => {
            if let Some(exp) = error.downcast_ref::<PracticeExperienceError>() {
                let resp = match exp {
                    PracticeExperienceError::NotFound => StatusCode::NOT_FOUND.into_response(),
                    PracticeExperienceError::InvalidInput(code) => {
                        let mut r = StatusCode::BAD_REQUEST.into_response();
                        r.extensions_mut().insert(ErrorCode(code));
                        r
                    }
                    PracticeExperienceError::LimitExceeded(code) => {
                        let mut r = StatusCode::CONFLICT.into_response();
                        r.extensions_mut().insert(ErrorCode(code));
                        r
                    }
                };
                return Ok(resp);
            }
            Err(error)
        }
    }
}

async fn serve(
    state: FeatureState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if !valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let query_raw = request.uri().query().map(str::to_owned);
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field: &str, max: usize| {
        params
            .remove(field)
            .filter(|value| valid_id(value, max))
            .ok_or(StatusCode::BAD_REQUEST)
    };

    use Resource::*;
    let action = match resource {
        WrongBookList => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let filter = q.remove("filter");
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::WrongBookList { filter }
        }
        WrongBookPut => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let problem_id = take("problem", MAX_ID_BYTES)?;
            let Json(input) = parse_body::<WrongBookUpdateInput>(&state, request).await?;
            Action::WrongBookPut { problem_id, input }
        }
        WrongBookDelete => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::WrongBookDelete {
                problem_id: take("problem", MAX_ID_BYTES)?,
            }
        }
        DraftsList => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let scope_key = q.remove("scope_key").filter(|v| !v.is_empty());
            let problem_id = q.remove("problem_id").filter(|v| !v.is_empty());
            let language = q.remove("language");
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::DraftsList {
                scope_key,
                problem_id,
                language,
            }
        }
        DraftsPut => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<DraftUpsertInput>(&state, request).await?;
            Action::DraftsPut { input }
        }
        DraftsDelete => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let scope_key = q.remove("scope_key").ok_or(StatusCode::BAD_REQUEST)?;
            let problem_id = q.remove("problem_id").ok_or(StatusCode::BAD_REQUEST)?;
            let language = q.remove("language").ok_or(StatusCode::BAD_REQUEST)?;
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::DraftsDelete {
                scope_key,
                problem_id,
                language,
            }
        }
        TemplatesList => {
            let mut q = parse_query_map(query_raw.as_deref())?;
            let language = q.remove("language");
            if !q.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::TemplatesList { language }
        }
        TemplatesCreate => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let Json(input) = parse_body::<TemplateCreateInput>(&state, request).await?;
            Action::TemplatesCreate { input }
        }
        TemplatesPut => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let id = take("id", 32)?
                .parse::<i64>()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            let Json(input) = parse_body::<TemplateUpdateInput>(&state, request).await?;
            Action::TemplatesPut { id, input }
        }
        TemplatesDelete => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let id = take("id", 32)?
                .parse::<i64>()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            Action::TemplatesDelete { id }
        }
        MasteryGet => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::MasteryGet
        }
    };

    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal) -> Result<Response> {
        match self {
            Self::WrongBookList { filter } => {
                map_experience_result(store.list_wrong_book(actor, filter.as_deref()).map(Json))
            }
            Self::WrongBookPut { problem_id, input } => map_experience_result(
                store
                    .update_wrong_book_entry(
                        actor,
                        &problem_id,
                        input.notes.as_deref(),
                        input.action.as_deref(),
                    )
                    .map(Json),
            ),
            Self::WrongBookDelete { problem_id } => {
                map_experience_result(store.delete_wrong_book_entry(actor, &problem_id).map(|ok| {
                    if ok {
                        StatusCode::NO_CONTENT
                    } else {
                        StatusCode::NOT_FOUND
                    }
                }))
            }
            Self::DraftsList {
                scope_key,
                problem_id,
                language,
            } => map_experience_result(
                store
                    .list_code_drafts(
                        actor,
                        scope_key.as_deref(),
                        problem_id.as_deref(),
                        language.as_deref(),
                    )
                    .map(|drafts| Json(json!({ "drafts": drafts }))),
            ),
            Self::DraftsPut { input } => map_experience_result(
                store
                    .upsert_code_draft(
                        actor,
                        &input.scope_key,
                        &input.problem_id,
                        &input.language,
                        &input.source,
                    )
                    .map(Json),
            ),
            Self::DraftsDelete {
                scope_key,
                problem_id,
                language,
            } => map_experience_result(
                store
                    .delete_code_draft(actor, &scope_key, &problem_id, &language)
                    .map(|ok| {
                        if ok {
                            StatusCode::NO_CONTENT
                        } else {
                            StatusCode::NOT_FOUND
                        }
                    }),
            ),
            Self::TemplatesList { language } => map_experience_result(
                store
                    .list_code_templates(actor, language.as_deref())
                    .map(|templates| Json(json!({ "templates": templates }))),
            ),
            Self::TemplatesCreate { input } => map_experience_result(
                store
                    .create_code_template(
                        actor,
                        &input.language,
                        &input.name,
                        &input.source,
                        input.is_default,
                    )
                    .map(|tpl| (StatusCode::CREATED, Json(tpl))),
            ),
            Self::TemplatesPut { id, input } => map_experience_result(
                store
                    .update_code_template(actor, id, &input.name, &input.source, input.is_default)
                    .map(Json),
            ),
            Self::TemplatesDelete { id } => {
                map_experience_result(store.delete_code_template(actor, id).map(|ok| {
                    if ok {
                        StatusCode::NO_CONTENT
                    } else {
                        StatusCode::NOT_FOUND
                    }
                }))
            }
            Self::MasteryGet => map_experience_result(store.knowledge_mastery(actor).map(Json)),
        }
    }
}
