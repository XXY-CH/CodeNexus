//! Core IDE endpoints: cross-device cloud code drafts and custom code templates.
//! Wrong book and knowledge tag mastery live in `codenexus-learning`.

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
        store::{PracticeExperienceError, Store},
        Result,
    },
};
use serde::Deserialize;
use serde_json::json;

use super::{
    api_errors::ErrorCode,
    browser,
    teaching::{parse_body, valid_escapes, valid_id},
    WebState,
};

#[derive(Clone, Copy)]
enum Resource {
    DraftsList,
    DraftsPut,
    DraftsDelete,
    TemplatesList,
    TemplatesCreate,
    TemplatesPut,
    TemplatesDelete,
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
    state: WebState,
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
    };

    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

impl Action {
    fn run(self, store: &mut Store, actor: &Principal) -> Result<Response> {
        match self {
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
        }
    }
}
