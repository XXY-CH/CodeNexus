use std::collections::HashMap;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, Path, Request, State},
    http::{Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    identity::Principal,
    runtime::{
        service::{no_store, parse_json_body, valid_escapes, valid_id},
        Result,
    },
};
use percent_encoding::percent_decode_str;
use serde::Deserialize;

use super::LearningState;
use crate::store::{LearningStore, PersonalList, ProblemShelf};

const MAX_LIST_TEXT: usize = 256;
const MAX_ID: usize = 4096;
const MAX_JSON: usize = 4096;

#[derive(Clone, Copy)]
enum Resource {
    Favorites,
    Favorite,
    Lists,
    List,
    ListProblems,
    ListProblem,
}

pub(super) fn router() -> Router<LearningState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route("/v2/me/favorites", route(M::GET, Favorites))
        .route(
            "/v2/me/favorites/{id}",
            route(M::PUT.or(M::DELETE), Favorite),
        )
        .route("/v2/me/problem-lists", route(M::GET.or(M::POST), Lists))
        .route(
            "/v2/me/problem-lists/{key}",
            route(M::PUT.or(M::DELETE), List),
        )
        .route(
            "/v2/me/problem-lists/{key}/problems",
            route(M::GET, ListProblems),
        )
        .route(
            "/v2/me/problem-lists/{key}/problems/{id}",
            route(M::PUT.or(M::DELETE), ListProblem),
        )
        .route_layer(middleware::from_fn(no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON))
}

fn route(methods: MethodFilter, resource: Resource) -> MethodRouter<LearningState> {
    on(
        methods,
        move |State(state): State<LearningState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(status) => status.into_response(),
            }
        },
    )
}

fn valid_list_text(value: &str) -> bool {
    value.len() <= MAX_LIST_TEXT && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

struct Page {
    after: Option<String>,
    limit: u16,
}

impl Page {
    fn parse(query: Option<&str>, max_cursor: usize) -> std::result::Result<Self, StatusCode> {
        let invalid = StatusCode::BAD_REQUEST;
        let mut after = None;
        let mut limit = None;
        for field in query
            .unwrap_or("")
            .split('&')
            .filter(|field| !field.is_empty())
        {
            let (key, raw) = field.split_once('=').ok_or(invalid)?;
            if !valid_escapes(raw) {
                return Err(invalid);
            }
            let raw = raw.replace('+', " ");
            let value = percent_decode_str(&raw)
                .decode_utf8()
                .map_err(|_| invalid)?;
            match key {
                "after" if after.is_none() && valid_id(&value, max_cursor) => {
                    after = Some(value.into_owned())
                }
                "limit" if limit.is_none() => {
                    limit = Some(
                        value
                            .parse::<u16>()
                            .ok()
                            .filter(|n| (1..=100).contains(n))
                            .ok_or(invalid)?,
                    );
                }
                _ => return Err(invalid),
            }
        }
        Ok(Self {
            after,
            limit: limit.unwrap_or(20),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    key: String,
    title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TitleInput {
    title: String,
}

enum Shelf {
    Favorites,
    List(String),
}

impl Shelf {
    fn as_ref(&self) -> ProblemShelf<'_> {
        match self {
            Self::Favorites => ProblemShelf::Favorites,
            Self::List(key) => ProblemShelf::List(key),
        }
    }
}

enum Action {
    Saved(Shelf, Page),
    Save(Shelf, String, bool),
    ListPage(Page),
    CreateList(ListInput),
    RenameList(String, String),
    DeleteList(String),
}

fn changed(exists: bool) -> Response {
    if exists {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
    .into_response()
}

async fn serve(
    state: LearningState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let viewer = state
        .pool
        .resolve_request_principal(request.headers(), &state.origin, request.method())
        .await?;
    let method = match request.method() {
        &Method::HEAD => Method::GET,
        method => method.clone(),
    };
    let query = request.uri().query();
    if !valid_escapes(request.uri().path()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field, max| {
        params
            .remove(field)
            .filter(|value| valid_id(value, max))
            .ok_or(StatusCode::BAD_REQUEST)
    };
    let paged = matches!(resource, Resource::Favorites | Resource::ListProblems)
        || matches!(resource, Resource::Lists) && method == Method::GET;
    let page = if paged {
        Some(Page::parse(
            query,
            if matches!(resource, Resource::Lists) {
                MAX_LIST_TEXT
            } else {
                MAX_ID
            },
        )?)
    } else {
        if query.is_some() {
            return Err(StatusCode::BAD_REQUEST);
        }
        None
    };

    use Resource::*;
    let action = match resource {
        Favorites => Action::Saved(Shelf::Favorites, page.expect("paged route")),
        Favorite => Action::Save(Shelf::Favorites, take("id", MAX_ID)?, method == Method::PUT),
        Lists if method == Method::GET => Action::ListPage(page.expect("paged route")),
        Lists => {
            let input: ListInput = parse_json_body(&state, request).await?;
            if !valid_list_text(&input.key) || !valid_list_text(&input.title) {
                return Err(StatusCode::BAD_REQUEST);
            }
            Action::CreateList(input)
        }
        List => {
            let key = take("key", MAX_LIST_TEXT)?;
            if !valid_list_text(&key) {
                return Err(StatusCode::BAD_REQUEST);
            }
            if method == Method::DELETE {
                Action::DeleteList(key)
            } else {
                let TitleInput { title } = parse_json_body(&state, request).await?;
                if !valid_list_text(&title) {
                    return Err(StatusCode::BAD_REQUEST);
                }
                Action::RenameList(key, title)
            }
        }
        ListProblems | ListProblem => {
            let key = take("key", MAX_LIST_TEXT)?;
            if !valid_list_text(&key) {
                return Err(StatusCode::BAD_REQUEST);
            }
            let shelf = Shelf::List(key);
            if let Some(page) = page {
                Action::Saved(shelf, page)
            } else {
                Action::Save(shelf, take("id", MAX_ID)?, method == Method::PUT)
            }
        }
    };

    state
        .pool
        .dispatch_with_principal(viewer, move |store, viewer| action.run(store, viewer))
        .await
}

impl Action {
    fn run(self, store: &mut LearningStore, viewer: &Principal) -> Result<Response> {
        Ok(match self {
            Self::Saved(shelf, page) => Json(store.saved_problems(
                viewer,
                shelf.as_ref(),
                page.after.as_deref(),
                page.limit,
            )?)
            .into_response(),
            Self::Save(shelf, id, true) => {
                changed(store.save_problem(viewer, shelf.as_ref(), &id)?)
            }
            Self::Save(shelf, id, false) => {
                store.remove_saved_problem(viewer, shelf.as_ref(), &id)?;
                StatusCode::NO_CONTENT.into_response()
            }
            Self::ListPage(page) => {
                Json(store.my_problem_lists(viewer, page.after.as_deref(), page.limit)?)
                    .into_response()
            }
            Self::CreateList(ListInput { key, title }) => {
                if store.create_problem_list(viewer, &key, &title)? {
                    (StatusCode::CREATED, Json(PersonalList { key, title })).into_response()
                } else {
                    StatusCode::CONFLICT.into_response()
                }
            }
            Self::RenameList(key, title) => {
                changed(store.rename_problem_list(viewer, &key, &title)?)
            }
            Self::DeleteList(key) => changed(store.delete_problem_list(viewer, &key)?),
        })
    }
}
