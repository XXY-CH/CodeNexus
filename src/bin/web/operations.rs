use axum::{
    extract::{
        rejection::PathRejection, DefaultBodyLimit, FromRequest, Path, Query, Request, State,
    },
    http::{header, Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use codenexus_core::identity::{zeroize_string, Role};
use codenexus_core::runtime::{
    store::{
        format_compliance_audit_csv, BatchAccountInput, CorrectionContext, CorrectionOutcome,
        CorrectionRequest, OperationError, OperationScope, RejudgeOutcome,
    },
    Result,
};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

use super::{api_errors::ErrorCode, browser, teaching, WebState};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeQuery {
    school_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rejudge {
    request_id: String,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Correction {
    context: Context,
    problem_id: String,
    original_revision: String,
    expected_judge_revision: String,
    judge_revision: String,
    request_id: String,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Context {
    Practice {},
    Assignment {
        class_id: String,
        assignment_id: String,
    },
    Contest {
        contest_id: String,
    },
}

pub(super) fn router() -> Router<WebState> {
    let batch_route = Router::new()
        .route("/v2/ops/accounts/batch-import", post(batch_import_accounts))
        .layer(DefaultBodyLimit::max(256 * 1024));
    Router::new()
        .route("/v2/ops/status", get(status))
        .route("/v2/ops/audit-export", get(export_audit))
        .route(
            "/v2/ops/site-policy",
            get(get_site_policy).post(update_site_policy),
        )
        .route("/v2/ops/accounts", get(list_accounts).post(create_account))
        .route("/v2/ops/accounts/{account_id}", post(update_account))
        .route(
            "/v2/ops/announcements",
            get(list_announcements).post(create_announcement),
        )
        .route(
            "/v2/ops/announcements/{id}",
            delete(deactivate_announcement),
        )
        .route("/v2/ops/submissions/{id}", get(handle))
        .route("/v2/ops/submissions/{id}/rejudge", post(handle))
        .route("/v2/ops/corrections", post(correct))
        .layer(DefaultBodyLimit::max(8192))
        .merge(batch_route)
        .route_layer(middleware::from_fn(browser::no_store))
}

fn identifier(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 4096 && !id.chars().any(char::is_control)
}

impl ScopeQuery {
    fn scope(&self) -> OperationScope<'_> {
        self.school_id
            .as_deref()
            .map_or(OperationScope::Site, OperationScope::School)
    }

    fn validate(&self) -> std::result::Result<(), StatusCode> {
        if self.school_id.as_deref().is_none_or(identifier) {
            Ok(())
        } else {
            Err(StatusCode::BAD_REQUEST)
        }
    }
}

async fn body<T: serde::de::DeserializeOwned>(
    request: Request,
    state: &WebState,
) -> std::result::Result<T, StatusCode> {
    tokio::time::timeout(
        Duration::from_secs(5),
        Json::<T>::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map(|body| body.0)
    .map_err(|err| match err.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })
}

pub(super) fn operation_response(result: Result<Response>) -> Result<Response> {
    match result {
        Ok(response) => Ok(response),
        Err(error) => {
            let (status, code) = match error.downcast_ref::<OperationError>() {
                Some(OperationError::AccessDenied | OperationError::Forbidden) => {
                    (StatusCode::FORBIDDEN, None)
                }
                Some(OperationError::NotFound) => (StatusCode::NOT_FOUND, None),
                Some(OperationError::InvalidInput(code)) => {
                    (StatusCode::BAD_REQUEST, Some(ErrorCode(code)))
                }
                Some(OperationError::SameCorrectionRevision) => (
                    StatusCode::BAD_REQUEST,
                    Some(ErrorCode("same_correction_revision")),
                ),
                Some(OperationError::InvalidKey) => (
                    StatusCode::BAD_REQUEST,
                    Some(ErrorCode("invalid_request_key")),
                ),
                Some(OperationError::CorrectionKeyConflict) => (
                    StatusCode::CONFLICT,
                    Some(ErrorCode("correction_key_conflict")),
                ),
                None => return Err(error),
            };
            let mut resp = status.into_response();
            if let Some(c) = code {
                resp.extensions_mut().insert(c);
            }
            Ok(resp)
        }
    }
}

async fn status(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let query = parse_scope_query(request.uri())?;
    let samples_enabled = state.gateway.samples.is_some();
    let services = state.services;
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let res = store.operational_health(actor, query.scope()).map(|h| {
                let events = store.judge_events_status().ok().map(
                    |(pending, oldest_age, latest_published)| {
                        let oldest_pending_age_seconds = oldest_age.map(|d| d.as_secs());
                        let latest_published_at = latest_published
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs());
                        json!({
                            "pending": pending,
                            "oldest_pending_age_seconds": oldest_pending_age_seconds,
                            "latest_published_at": latest_published_at,
                        })
                    },
                );
                Json(json!({
                    "queued_python": h.queued_python,
                    "running_python": h.running_python,
                    "queued_cpp": h.queued_cpp,
                    "running_cpp": h.running_cpp,
                    "finished_last_hour": h.finished_last_hour,
                    "system_errors_last_hour": h.system_errors_last_hour,
                    "enabled_languages": h.enabled_languages,
                    "samples_enabled": samples_enabled,
                    "services": services,
                    "events": events,
                }))
                .into_response()
            });
            operation_response(res)
        })
        .await
}

fn parse_scope_query(uri: &axum::http::Uri) -> std::result::Result<ScopeQuery, StatusCode> {
    if !teaching::valid_escapes(uri.path())
        || uri.query().is_some_and(|raw| !teaching::valid_escapes(raw))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) =
        Query::<ScopeQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    query.validate()?;
    Ok(query)
}

async fn correct(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let query = parse_scope_query(request.uri())?;
    let input: Correction = body(request, &state).await?;
    if ![
        &input.problem_id,
        &input.original_revision,
        &input.expected_judge_revision,
        &input.judge_revision,
    ]
    .into_iter()
    .all(|id| identifier(id))
        || input
            .reason
            .as_deref()
            .is_some_and(|r| r.len() > 512 || r.chars().any(char::is_control))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let context = match &input.context {
                Context::Practice {} => CorrectionContext::Practice,
                Context::Assignment {
                    class_id,
                    assignment_id,
                } if identifier(class_id) && identifier(assignment_id) => {
                    CorrectionContext::Assignment {
                        class_id,
                        assignment_id,
                    }
                }
                Context::Contest { contest_id } if identifier(contest_id) => {
                    CorrectionContext::Contest { contest_id }
                }
                _ => return Ok(StatusCode::BAD_REQUEST.into_response()),
            };
            let result = store
                .rejudge_with_correction(
                    actor,
                    query.scope(),
                    CorrectionRequest {
                        context,
                        problem_id: &input.problem_id,
                        original_revision: &input.original_revision,
                        expected_judge_revision: &input.expected_judge_revision,
                        judge_revision: &input.judge_revision,
                        key: &input.request_id,
                    },
                )
                .map(|outcome| match outcome {
                    CorrectionOutcome::Requeued { submissions } => (
                        StatusCode::ACCEPTED,
                        Json(json!({"outcome":"requeued","submissions":submissions})),
                    )
                        .into_response(),
                    CorrectionOutcome::AlreadyRequested { submissions } => {
                        Json(json!({"outcome":"already_requested","submissions":submissions}))
                            .into_response()
                    }
                    CorrectionOutcome::NotFound => StatusCode::NOT_FOUND.into_response(),
                    CorrectionOutcome::RevisionChanged => (
                        StatusCode::CONFLICT,
                        Json(json!({"outcome":"revision_changed"})),
                    )
                        .into_response(),
                });
            operation_response(result)
        })
        .await
}

async fn handle(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let query = parse_scope_query(request.uri())?;
    let Path(id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !identifier(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let rejudge = if request.method() == Method::POST {
        let parsed = body::<Rejudge>(request, &state).await?;
        if parsed
            .reason
            .as_deref()
            .is_some_and(|r| r.len() > 512 || r.chars().any(char::is_control))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Some(parsed)
    } else {
        None
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let scope = query.scope();
            let result = if let Some(body) = rejudge {
                store
                    .rejudge_submission(actor, scope, &id, &body.request_id)
                    .map(|result| match result {
                        RejudgeOutcome::Requeued => {
                            (StatusCode::ACCEPTED, Json(json!({"outcome":"requeued"})))
                                .into_response()
                        }
                        RejudgeOutcome::AlreadyRequested => {
                            Json(json!({"outcome":"already_requested"})).into_response()
                        }
                        RejudgeOutcome::NotFound => StatusCode::NOT_FOUND.into_response(),
                    })
            } else {
                store
                    .operational_submission(actor, scope, &id)
                    .map(|result| match result {
                        Some(record) => Json(record).into_response(),
                        None => StatusCode::NOT_FOUND.into_response(),
                    })
            };
            operation_response(result)
        })
        .await
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountsQuery {
    q: Option<String>,
    limit: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateAccountInput {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    reset_password: Option<String>,
    #[serde(default)]
    is_site_operator: Option<bool>,
    #[serde(default)]
    add_school_admin: Option<String>,
    #[serde(default)]
    remove_school_admin: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateAccountInput {
    id: String,
    password: String,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    is_site_operator: bool,
    #[serde(default)]
    school_admin_id: Option<String>,
}

impl Drop for CreateAccountInput {
    fn drop(&mut self) {
        zeroize_string(&mut self.password);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SitePolicyInput {
    #[serde(default)]
    allow_self_registration: Option<bool>,
    #[serde(default)]
    guest_public_access: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BatchImportItemInput {
    pub(super) id: String,
    #[serde(default)]
    pub(super) password: Option<String>,
    #[serde(default)]
    pub(super) role: Option<String>,
}

impl Drop for BatchImportItemInput {
    fn drop(&mut self) {
        if let Some(pw) = &mut self.password {
            zeroize_string(pw);
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BatchImportBody {
    pub(super) accounts: Vec<BatchImportItemInput>,
}

impl Drop for UpdateAccountInput {
    fn drop(&mut self) {
        if let Some(pw) = &mut self.reset_password {
            zeroize_string(pw);
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateAnnouncementInput {
    title: String,
    body: String,
    #[serde(default = "default_ann_severity")]
    severity: String,
}

fn default_ann_severity() -> String {
    "info".to_owned()
}

async fn list_accounts(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let uri = request.uri();
    if !teaching::valid_escapes(uri.path())
        || uri.query().is_some_and(|q| !teaching::valid_escapes(q))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Query(query) =
        Query::<AccountsQuery>::try_from_uri(uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .list_managed_accounts(actor, query.q.as_deref(), limit)
                .map(|accounts| Json(json!({ "accounts": accounts })).into_response());
            operation_response(result)
        })
        .await
}

async fn get_site_policy(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            // Restrict ops policy endpoint to site operators.
            let privs = store.viewer_privileges(actor)?;
            if !privs.is_site_operator {
                return Ok(StatusCode::FORBIDDEN.into_response());
            }
            let policy = store.site_policy()?;
            Ok(Json(policy).into_response())
        })
        .await
}

async fn update_site_policy(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let input = body::<SitePolicyInput>(request, &state).await?;
    let state_clone = state.clone();
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store.update_site_policy(
                actor,
                input.allow_self_registration,
                input.guest_public_access,
            );
            match result {
                Ok(policy) => {
                    state_clone.set_cached_site_policy(policy);
                    Ok(Json(policy).into_response())
                }
                Err(err) => operation_response(Err(err)),
            }
        })
        .await
}

async fn create_account(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let input = body::<CreateAccountInput>(request, &state).await?;
    let role = match input.role.as_deref() {
        None | Some("student") => Role::Student,
        Some("teacher") => Role::Teacher,
        Some(_) => return Err(StatusCode::BAD_REQUEST),
    };
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .create_managed_account(
                    actor,
                    &input.id,
                    role,
                    &input.password,
                    input.is_site_operator,
                    input.school_admin_id.as_deref(),
                )
                .map(|acct| (StatusCode::CREATED, Json(acct)).into_response());
            operation_response(result)
        })
        .await
}

async fn batch_import_accounts(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let input = body_with_limit::<BatchImportBody>(request, 256 * 1024).await?;
    let mut items = Vec::with_capacity(input.accounts.len());
    for entry in &input.accounts {
        let role = match entry.role.as_deref() {
            None | Some("") | Some("student") => Some(Role::Student),
            Some("teacher") => Some(Role::Teacher),
            Some(_) => return Err(StatusCode::BAD_REQUEST),
        };
        items.push(BatchAccountInput {
            id: entry.id.clone(),
            password: entry.password.clone(),
            role,
        });
    }
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .batch_import_accounts(actor, None, &items)
                .map(|report| Json(report).into_response());
            operation_response(result)
        })
        .await
}

pub(super) async fn body_with_limit<T: serde::de::DeserializeOwned>(
    request: Request,
    max_bytes: usize,
) -> std::result::Result<T, StatusCode> {
    let bytes = axum::body::to_bytes(request.into_body(), max_bytes)
        .await
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)
}

async fn update_account(
    State(state): State<WebState>,
    path: std::result::Result<Path<String>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Path(account_id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if !identifier(&account_id) || request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let input = body::<UpdateAccountInput>(request, &state).await?;
    let role = match input.role.as_deref() {
        None => None,
        Some("student") => Some(Role::Student),
        Some("teacher") => Some(Role::Teacher),
        Some(_) => return Err(StatusCode::BAD_REQUEST),
    };
    let target_id = account_id.clone();
    let resp = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .update_managed_account(
                    actor,
                    &account_id,
                    input.enabled,
                    role,
                    input.reset_password.as_deref(),
                    input.is_site_operator,
                    input.add_school_admin.as_deref(),
                    input.remove_school_admin.as_deref(),
                )
                .map(|acct| Json(acct).into_response());
            operation_response(result)
        })
        .await?;
    if resp.status().is_success() {
        state.browser.invalidate_account_sessions(&target_id);
        tracing::info!(target = %target_id, "site operator updated managed account");
    }
    Ok(resp)
}

async fn list_announcements(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .list_all_announcements(actor)
                .map(|items| Json(json!({ "announcements": items })).into_response());
            operation_response(result)
        })
        .await
}

async fn create_announcement(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let input = body::<CreateAnnouncementInput>(request, &state).await?;
    let resp = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store
                .create_announcement(actor, &input.title, &input.body, &input.severity)
                .map(|ann| (StatusCode::CREATED, Json(ann)).into_response());
            operation_response(result)
        })
        .await?;
    if resp.status() == StatusCode::CREATED {
        super::community::invalidate_announcements_cache();
    }
    Ok(resp)
}

async fn deactivate_announcement(
    State(state): State<WebState>,
    path: std::result::Result<Path<i64>, PathRejection>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Path(id) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if id <= 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let resp = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store.deactivate_announcement(actor, id).map(|ok| {
                if ok {
                    StatusCode::NO_CONTENT.into_response()
                } else {
                    StatusCode::NOT_FOUND.into_response()
                }
            });
            operation_response(result)
        })
        .await?;
    if resp.status() == StatusCode::NO_CONTENT {
        super::community::invalidate_announcements_cache();
    }
    Ok(resp)
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditExportQuery {
    format: Option<String>,
    limit: Option<i64>,
}

async fn export_audit(
    State(state): State<WebState>,
    request: Request,
) -> std::result::Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Query(query) = Query::<AuditExportQuery>::try_from_uri(request.uri())
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let fmt = query
        .format
        .as_deref()
        .unwrap_or("json")
        .to_ascii_lowercase();
    if !matches!(fmt.as_str(), "json" | "csv") {
        return Err(StatusCode::BAD_REQUEST);
    }
    let limit = query.limit.unwrap_or(500).clamp(1, 5000);
    state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let result = store.export_compliance_audit(actor, limit).map(|entries| {
                if fmt == "csv" {
                    let csv = format_compliance_audit_csv(&entries);
                    (
                        [
                            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                            (
                                header::CONTENT_DISPOSITION,
                                "attachment; filename=\"codenexus-compliance-audit.csv\"",
                            ),
                        ],
                        csv,
                    )
                        .into_response()
                } else {
                    let exported_at = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    Json(json!({
                        "exported_at": exported_at,
                        "count": entries.len(),
                        "entries": entries,
                    }))
                    .into_response()
                }
            });
            operation_response(result)
        })
        .await
}
