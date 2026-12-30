use std::time::Duration;

use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get},
    Json, Router,
};
use codenexus_core::{
    api_keys::{
        available_scopes_for_role, is_valid_api_key, required_scope_for_route, ApiRoutePolicy,
        ApiScope, API_KEY_PREFIX,
    },
    runtime::store::ApiKeyError,
};
use serde::Deserialize;
use serde_json::json;
use tokio::time::timeout;

use super::{api_errors::ErrorCode, browser, WebState};

const MAX_BODY_BYTES: usize = 8 * 1024;
const BODY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateKeyInput {
    name: String,
    scopes: Vec<ApiScope>,
    #[serde(default)]
    expires_in_days: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditQuery {
    key_id: Option<String>,
    limit: Option<i64>,
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/me/api-keys", get(list_keys).post(create_key))
        .route("/v2/me/api-keys/{key_id}", delete(revoke_key))
        .route("/v2/me/api-keys/audit", get(list_audit))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(middleware::from_fn(browser::no_store))
}

async fn list_keys(
    State(state): State<WebState>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    state
        .browser
        .dispatch_authenticated(&token, |store, actor| {
            let keys = store.list_api_keys(actor)?;
            let available_scopes = available_scopes_for_role(actor.role());
            Ok(Json(json!({
                "keys": keys,
                "available_scopes": available_scopes,
            }))
            .into_response())
        })
        .await
}

async fn create_key(
    State(state): State<WebState>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if token.starts_with(API_KEY_PREFIX) {
        return Ok((
            StatusCode::FORBIDDEN,
            axum::Extension(ErrorCode("forbidden")),
            Json(json!({
                "error": "forbidden",
                "message": "API 密钥不允许创建其他密钥，请使用登录会话操作",
            })),
        )
            .into_response());
    }
    let Json(input) = timeout(
        BODY_TIMEOUT,
        Json::<CreateKeyInput>::from_request(request, &state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|err| match err.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })?;
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if actor.is_api_key() {
                return Ok(StatusCode::FORBIDDEN.into_response());
            }
            match store.create_api_key(actor, &input.name, &input.scopes, input.expires_in_days) {
                Ok(created) => Ok((StatusCode::CREATED, Json(created)).into_response()),
                Err(err) => {
                    if let Some(api_err) = err.downcast_ref::<ApiKeyError>() {
                        let status = match api_err {
                            ApiKeyError::InvalidName
                            | ApiKeyError::InvalidScopes(_)
                            | ApiKeyError::InvalidTtl => StatusCode::BAD_REQUEST,
                            ApiKeyError::LimitReached => StatusCode::CONFLICT,
                            ApiKeyError::NotFound => StatusCode::NOT_FOUND,
                        };
                        return Ok((
                            status,
                            axum::Extension(ErrorCode("invalid_api_key_request")),
                            Json(json!({
                                "error": "invalid_api_key_request",
                                "message": api_err.to_string(),
                            })),
                        )
                            .into_response());
                    }
                    Err(err)
                }
            }
        })
        .await
}

async fn revoke_key(
    State(state): State<WebState>,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Path(key_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if key_id.trim().is_empty() || key_id.len() > 64 || key_id.chars().any(char::is_control) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    if token.starts_with(API_KEY_PREFIX) {
        return Ok((
            StatusCode::FORBIDDEN,
            axum::Extension(ErrorCode("forbidden")),
            Json(json!({
                "error": "forbidden",
                "message": "API 密钥不允许吊销密钥，请使用登录会话操作",
            })),
        )
            .into_response());
    }
    let (status, actor_id) = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if actor.is_api_key() {
                return Ok((StatusCode::FORBIDDEN, None));
            }
            let revoked = store.revoke_api_key(actor, &key_id)?;
            Ok(if revoked {
                (StatusCode::NO_CONTENT, Some(actor.id().to_owned()))
            } else {
                (StatusCode::NOT_FOUND, None)
            })
        })
        .await?;
    if let Some(id) = actor_id {
        state.browser.invalidate_account_sessions(&id);
    }
    Ok(status.into_response())
}

async fn list_audit(
    State(state): State<WebState>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Query(query) =
        Query::<AuditQuery>::try_from_uri(request.uri()).map_err(|_| StatusCode::BAD_REQUEST)?;
    if let Some(ref key_id) = query.key_id {
        if key_id.trim().is_empty() || key_id.len() > 64 || key_id.chars().any(char::is_control) {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let entries = store.list_api_key_audit(actor, query.key_id.as_deref(), limit)?;
            Ok(Json(json!({ "entries": entries })).into_response())
        })
        .await
}

/// Centralized scope-enforcement and audit-logging middleware for `cn_ak_...` API keys.
///
/// Regular interactive browser sessions and 43-char login tokens pass straight through
/// with zero database overhead.
pub(super) async fn enforce_api_key_scope(
    State(state): State<WebState>,
    request: Request,
    next: Next,
) -> Response {
    let bearer_api_key = {
        let mut values = request.headers().get_all(header::AUTHORIZATION).iter();
        match (values.next(), values.next()) {
            (Some(first), None) => first
                .to_str()
                .ok()
                .and_then(|v| v.strip_prefix("Bearer "))
                .filter(|token| token.starts_with(API_KEY_PREFIX))
                .map(str::to_owned),
            _ => None,
        }
    };

    let Some(token) = bearer_api_key else {
        return next.run(request).await;
    };

    if !is_valid_api_key(&token) {
        return (
            StatusCode::UNAUTHORIZED,
            [(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store"),
            )],
            Json(json!({ "error": "unauthorized", "message": "无效的 API 密钥格式" })),
        )
            .into_response();
    }

    let method = request.method().as_str().to_owned();
    let path = request.uri().path().to_owned();
    let policy = required_scope_for_route(&method, &path);

    if policy == ApiRoutePolicy::Public {
        return next.run(request).await;
    }

    let auth_token = token.clone();
    let principal =
        match state
            .browser
            .dispatch(move |store| store.authenticate_api_key(&auth_token))
            .await
        {
            Ok(Some(principal)) => principal,
            Ok(None) => {
                return (
                StatusCode::UNAUTHORIZED,
                [(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"))],
                Json(json!({ "error": "unauthorized", "message": "API 密钥无效、已过期或已吊销" })),
            )
                .into_response();
            }
            Err(status) => return status.into_response(),
        };

    let key_id = principal.api_key_id().unwrap_or_default().to_owned();
    let account_id = principal.id().to_owned();

    match policy {
        ApiRoutePolicy::Public => unreachable!(),
        ApiRoutePolicy::SessionOnly => {
            let (k, a, m, p) = (key_id, account_id, method, path);
            let _ = state
                .browser
                .dispatch(move |store| {
                    store.record_api_key_audit(&k, &a, &m, &p, "session_only", 403)
                })
                .await;
            (
                StatusCode::FORBIDDEN,
                [(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"))],
                Json(json!({
                    "error": "forbidden",
                    "message": "该接口仅允许交互式登录会话操作，API 密钥不可执行会话或密钥管理写操作",
                })),
            )
                .into_response()
        }
        ApiRoutePolicy::Require(scope) => {
            if !principal.allows(scope) {
                let scope_name = scope.as_str().to_owned();
                let (k, a, m, p, s) = (key_id, account_id, method, path, scope_name.clone());
                let _ = state
                    .browser
                    .dispatch(move |store| store.record_api_key_audit(&k, &a, &m, &p, &s, 403))
                    .await;
                return (
                    StatusCode::FORBIDDEN,
                    [(
                        header::CACHE_CONTROL,
                        header::HeaderValue::from_static("no-store"),
                    )],
                    Json(json!({
                        "error": "insufficient_scope",
                        "required_scope": scope_name,
                        "message": format!("当前 API 密钥缺少所需权限范围：{}", scope.as_str()),
                    })),
                )
                    .into_response();
            }

            let response = next.run(request).await;
            let status_code = response.status().as_u16();
            let scope_name = scope.as_str().to_owned();
            let browser = state.browser.clone();
            tokio::spawn(async move {
                let _ = browser
                    .dispatch(move |store| {
                        store.record_api_key_audit(
                            &key_id,
                            &account_id,
                            &method,
                            &path,
                            &scope_name,
                            status_code,
                        )
                    })
                    .await;
            });
            response
        }
    }
}
