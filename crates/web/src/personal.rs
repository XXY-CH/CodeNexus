//! Core personal account & submission source endpoints.
//! Favorites & problem lists live in `codenexus-learning`.

use std::collections::HashMap;

use axum::{
    extract::{rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{on, MethodFilter, MethodRouter},
    Json, Router,
};
use codenexus_core::{
    identity::{zeroize_string, Principal},
    runtime::{
        store::{PasswordChangeError, Store},
        Result,
    },
};
use serde::{Deserialize, Serialize};

use super::{api_errors::ErrorCode, browser, WebState};

const MAX_ID: usize = 4096;
const MAX_JSON: usize = 4096;

#[derive(Clone, Copy)]
enum Resource {
    Source,
    Diagnostic,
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

fn route(methods: MethodFilter, resource: Resource) -> MethodRouter<WebState> {
    on(
        methods,
        move |State(state): State<WebState>, params, request| async move {
            match serve(state, resource, params, request).await {
                Ok(response) => response,
                Err(status) => status.into_response(),
            }
        },
    )
}

type HttpResult<T> = std::result::Result<T, StatusCode>;

async fn serve(
    state: WebState,
    resource: Resource,
    params: std::result::Result<Path<HashMap<String, String>>, PathRejection>,
    request: Request,
) -> HttpResult<Response> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if !valid_escapes(request.uri().path()) || request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(mut params) = params.map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut take = |field, max| {
        params
            .remove(field)
            .filter(|value| valid_id(value, max))
            .ok_or(StatusCode::BAD_REQUEST)
    };

    use Resource::*;
    let action = match resource {
        Source => Action::Source(take("id", MAX_ID)?),
        Diagnostic => Action::Diagnostic(take("id", MAX_ID)?),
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

async fn body<T: serde::de::DeserializeOwned>(state: &WebState, request: Request) -> HttpResult<T> {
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

enum Action {
    Source(String),
    Diagnostic(String),
    ChangePassword(String, PasswordInput),
}

fn found<T: Serialize>(value: Option<T>) -> Response {
    match value {
        Some(value) => Json(value).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

impl Action {
    fn run(self, store: &mut Store, viewer: &Principal) -> Result<Response> {
        Ok(match self {
            Self::Source(id) => found(store.own_submission_source(viewer, &id)?),
            Self::Diagnostic(id) => found(store.visible_own_compilation_diagnostic(viewer, &id)?),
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
