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
        store::PracticeExperienceError,
        Result,
    },
};
use serde::Deserialize;

use super::LearningState;
use crate::store::LearningStore;

#[derive(Clone, Copy)]
enum Resource {
    WrongBookList,
    WrongBookPut,
    WrongBookDelete,
    MasteryGet,
}

pub(super) fn router() -> Router<LearningState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route("/v2/me/wrong-book", route(M::GET, WrongBookList))
        .route(
            "/v2/me/wrong-book/{problem}",
            route(M::PUT, WrongBookPut).merge(route(M::DELETE, WrongBookDelete)),
        )
        .route("/v2/me/mastery", route(M::GET, MasteryGet))
        .route_layer(middleware::from_fn(no_store))
        .layer(DefaultBodyLimit::max(128 * 1024))
}

fn route(method: MethodFilter, resource: Resource) -> MethodRouter<LearningState> {
    on(
        method,
        move |State(state): State<LearningState>, params, request| async move {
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
        if map.insert(k.into_owned(), v.into_owned()).is_some() {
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
    state: LearningState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = authenticated_token(request.headers(), &state.origin, request.method())?.to_owned();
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
            let input: WrongBookUpdateInput = parse_json_body(&state, request).await?;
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
        MasteryGet => {
            if query_raw.is_some() {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::MasteryGet
        }
    };

    state
        .pool
        .dispatch_authenticated(&token, move |store, actor| action.run(store, actor))
        .await
}

impl Action {
    fn run(self, store: &mut LearningStore, actor: &Principal) -> Result<Response> {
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
            Self::MasteryGet => map_experience_result(store.knowledge_mastery(actor).map(Json)),
        }
    }
}
