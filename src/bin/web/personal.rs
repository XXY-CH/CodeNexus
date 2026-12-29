use std::collections::HashMap;

use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRef, FromRequest, Path, Request, State,
    },
    http::{Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    identity::{zeroize_string, Principal},
    runtime::{
        store::{PasswordChangeError, PersonalList, ProblemShelf, Store},
        Result,
    },
};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};

use super::{api_errors::ErrorCode, browser, feature_service::FeatureState, WebState};

const MAX_LIST_TEXT: usize = 256;
const MAX_ID: usize = 4096;
const MAX_JSON: usize = 4096;

#[derive(Clone, Copy)]
enum Resource {
    Source,
    Diagnostic,
    Favorites,
    Favorite,
    Lists,
    List,
    ListProblems,
    ListProblem,
    Password,
}

pub(super) fn router() -> Router<WebState> {
    use MethodFilter as M;
    use Resource::*;
    Router::new()
        .route("/v2/me/password", route(M::POST, Password))
        .route("/v2/submissions/{id}/source", route(M::GET, Source))
        .route(
            "/v2/submissions/{id}/compilation-diagnostic",
            route(M::GET, Diagnostic),
        )
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON))
}

pub(super) fn learning_routes() -> Router<FeatureState> {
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
        .route_layer(middleware::from_fn(browser::no_store))
        .layer(DefaultBodyLimit::max(MAX_JSON))
}

fn route<S>(methods: MethodFilter, resource: Resource) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
    FeatureState: FromRef<S>,
{
    on(
        methods,
        move |State(state): State<FeatureState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(status) => status.into_response(),
            }
        },
    )
}

type HttpResult<T> = std::result::Result<T, StatusCode>;

async fn serve(
    state: FeatureState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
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
        Source => Action::Source(take("id", MAX_ID)?),
        Diagnostic => Action::Diagnostic(take("id", MAX_ID)?),
        Favorites => Action::Saved(Shelf::Favorites, page.expect("paged route")),
        Favorite => Action::Save(Shelf::Favorites, take("id", MAX_ID)?, method == Method::PUT),
        Lists if method == Method::GET => Action::ListPage(page.expect("paged route")),
        Lists => {
            let input: ListInput = body(&state, request).await?;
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
                let TitleInput { title } = body(&state, request).await?;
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
        Password => {
            let input: PasswordInput = body(&state, request).await?;
            Action::ChangePassword(token.clone(), input)
        }
    };
    let is_password_change = matches!(action, Action::ChangePassword(_, _));
    let (resp, changed_actor) = state
        .browser
        .dispatch_authenticated(&token, move |store, viewer| {
            let resp = action.run(store, viewer)?;
            let evict_id = if is_password_change && resp.status() == StatusCode::NO_CONTENT {
                Some(viewer.id().to_owned())
            } else {
                None
            };
            Ok((resp, evict_id))
        })
        .await?;
    if let Some(id) = changed_actor {
        state.browser.invalidate_account_sessions(&id);
    }
    Ok(resp)
}

async fn body<T: serde::de::DeserializeOwned>(
    state: &FeatureState,
    request: Request,
) -> HttpResult<T> {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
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

pub(super) fn valid_escapes(value: &str) -> bool {
    value.bytes().enumerate().all(|(index, byte)| {
        byte != b'%'
            || value
                .as_bytes()
                .get(index + 1..index + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

fn valid_id(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.contains('\0')
}

fn valid_list_text(value: &str) -> bool {
    value.len() <= MAX_LIST_TEXT && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

struct Page {
    after: Option<String>,
    limit: u16,
}

impl Page {
    fn parse(query: Option<&str>, max_cursor: usize) -> HttpResult<Self> {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordInput {
    current_password: String,
    new_password: String,
}

impl Drop for PasswordInput {
    fn drop(&mut self) {
        zeroize_string(&mut self.current_password);
        zeroize_string(&mut self.new_password);
    }
}

enum Shelf {
    Favorites,
    List(String),
}

impl Shelf {
    fn as_core(&self) -> ProblemShelf<'_> {
        match self {
            Self::Favorites => ProblemShelf::Favorites,
            Self::List(key) => ProblemShelf::List(key),
        }
    }
}

enum Action {
    Source(String),
    Diagnostic(String),
    Saved(Shelf, Page),
    Save(Shelf, String, bool),
    ListPage(Page),
    CreateList(ListInput),
    RenameList(String, String),
    DeleteList(String),
    ChangePassword(String, PasswordInput),
}

fn found<T: Serialize>(value: Option<T>) -> Response {
    match value {
        Some(value) => Json(value).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn changed(exists: bool) -> Response {
    if exists {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
    .into_response()
}

impl Action {
    fn run(self, store: &mut Store, viewer: &Principal) -> Result<Response> {
        Ok(match self {
            Self::Source(id) => found(store.own_submission_source(viewer, &id)?),
            Self::Diagnostic(id) => found(store.visible_own_compilation_diagnostic(viewer, &id)?),
            Self::Saved(shelf, page) => Json(store.saved_problems(
                viewer,
                shelf.as_core(),
                page.after.as_deref(),
                page.limit,
            )?)
            .into_response(),
            Self::Save(shelf, id, true) => {
                changed(store.save_problem(viewer, shelf.as_core(), &id)?)
            }
            Self::Save(shelf, id, false) => {
                store.remove_saved_problem(viewer, shelf.as_core(), &id)?;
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
            Self::ChangePassword(token, input) => {
                match store.change_own_password(
                    viewer,
                    &token,
                    &input.current_password,
                    &input.new_password,
                )? {
                    Ok(()) => StatusCode::NO_CONTENT.into_response(),
                    Err(PasswordChangeError::WrongCurrentPassword) => {
                        let mut resp = StatusCode::FORBIDDEN.into_response();
                        resp.extensions_mut()
                            .insert(ErrorCode("wrong_current_password"));
                        resp
                    }
                    Err(PasswordChangeError::InvalidPassword) => {
                        let mut resp = StatusCode::BAD_REQUEST.into_response();
                        resp.extensions_mut().insert(ErrorCode("invalid_password"));
                        resp
                    }
                    Err(PasswordChangeError::NotFound) => StatusCode::NOT_FOUND.into_response(),
                }
            }
        })
    }
}
