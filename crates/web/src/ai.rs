use std::{
    collections::{HashMap, VecDeque},
    env,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use axum::{
    extract::{DefaultBodyLimit, FromRequest, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use codenexus_core::{
    ai::{
        generate_problem_draft, generate_student_hint, valid_ai_token, AiBackend, AiChatClient,
        AiOperation, ProblemDraftRequest, RemoteAiClient, StudentHintPromptInput,
    },
    classroom::ProviderError,
    identity::Role,
    judging::SubmissionContext,
    runtime::store::ProblemPrefix,
};
use serde::Deserialize;
use serde_json::json;
use tokio::{sync::Semaphore, time::timeout};

use super::{api_errors::ErrorCode, browser, WebState};

const DRAFT_TIMEOUT: Duration = AiOperation::Draft.timeout();
const HINT_TIMEOUT: Duration = AiOperation::Hint.timeout();
const BODY_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BODY_BYTES: usize = 16 * 1024;

static DRAFT_JOBS: Semaphore = Semaphore::const_new(2);
static HINT_JOBS: Semaphore = Semaphore::const_new(4);

const AI_RATE_WINDOW: Duration = Duration::from_secs(60);
const AI_RATE_LIMIT_PER_USER: usize = 8;
const AI_RATE_MAX_ACCOUNTS: usize = 4096;

fn allow_ai_user_request(account_id: &str) -> bool {
    static BUCKETS: OnceLock<Mutex<HashMap<String, VecDeque<Instant>>>> = OnceLock::new();
    let map = BUCKETS.get_or_init(|| Mutex::new(HashMap::new()));
    let now = Instant::now();
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= AI_RATE_MAX_ACCOUNTS && !guard.contains_key(account_id) {
        guard.retain(|_, q| {
            while q
                .front()
                .is_some_and(|&t| now.duration_since(t) >= AI_RATE_WINDOW)
            {
                q.pop_front();
            }
            !q.is_empty()
        });
        if guard.len() >= AI_RATE_MAX_ACCOUNTS {
            return false;
        }
    }
    let queue = guard.entry(account_id.to_owned()).or_default();
    while queue
        .front()
        .is_some_and(|&t| now.duration_since(t) >= AI_RATE_WINDOW)
    {
        queue.pop_front();
    }
    if queue.len() >= AI_RATE_LIMIT_PER_USER {
        return false;
    }
    queue.push_back(now);
    true
}

fn daily_request_limit(value: Result<String, env::VarError>) -> Result<u32, StatusCode> {
    match value {
        Err(env::VarError::NotPresent) => Ok(100),
        Ok(value) => value
            .trim()
            .parse()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
        Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE),
    }
}

pub(super) struct AiQuota {
    browser: browser::BrowserService,
    account_id: String,
}

pub(super) enum AiCallError {
    Quota(StatusCode),
    Provider(ProviderError),
}

impl AiQuota {
    pub(super) fn new(state: &WebState, account_id: &str) -> Self {
        Self {
            browser: state.browser.clone(),
            account_id: account_id.to_owned(),
        }
    }

    // Only called inside spawn_blocking, after client validation and before inference.
    pub(super) fn reserve(&self) -> Result<(), StatusCode> {
        let limit = daily_request_limit(env::var("CODENEXUS_AI_DAILY_REQUEST_LIMIT"))?;
        if limit == 0 || !allow_ai_user_request(&self.account_id) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let id = self.account_id.clone();
        let admitted = tokio::runtime::Handle::current().block_on(
            self.browser
                .dispatch(move |store| store.reserve_ai_request(&id, limit)),
        )?;
        if admitted {
            Ok(())
        } else {
            Err(StatusCode::TOO_MANY_REQUESTS)
        }
    }

    pub(super) fn client(
        &self,
        config: &AiEndpointConfig,
        timeout: Duration,
    ) -> Result<Box<dyn AiBackend>, AiCallError> {
        let client = config.client(timeout).map_err(AiCallError::Provider)?;
        self.reserve().map_err(AiCallError::Quota)?;
        Ok(client)
    }
}

#[derive(Clone)]
pub(super) enum AiProviderConfig {
    Disabled,
    Invalid,
    Configured(Arc<AiEndpointConfig>),
}

pub(super) struct AiEndpointConfig {
    pub(super) model: String,
    backend: Backend,
}

enum Backend {
    Local {
        endpoint: String,
        api_key: Option<String>,
    },
    Remote {
        base: String,
        token: String,
    },
}

impl AiEndpointConfig {
    pub(super) fn client(&self, timeout: Duration) -> Result<Box<dyn AiBackend>, ProviderError> {
        match &self.backend {
            Backend::Local { endpoint, api_key } => Ok(Box::new(AiChatClient::new(
                endpoint,
                &self.model,
                api_key.as_deref(),
                timeout,
            )?)),
            Backend::Remote { base, token } => {
                Ok(Box::new(RemoteAiClient::new(base, token, timeout)?))
            }
        }
    }
}

fn env_first(primary: &str, fallback: &str) -> Result<Option<String>, ()> {
    match env::var(primary) {
        Ok(val) => Ok(Some(val)),
        Err(env::VarError::NotUnicode(_)) => Err(()),
        Err(env::VarError::NotPresent) => match env::var(fallback) {
            Ok(val) => Ok(Some(val)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(env::VarError::NotUnicode(_)) => Err(()),
        },
    }
}

impl AiProviderConfig {
    pub(super) fn mode_label(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Invalid => "invalid",
            Self::Configured(cfg) => match cfg.backend {
                Backend::Local { .. } => "local",
                Backend::Remote { .. } => "remote",
            },
        }
    }

    pub(super) fn from_env() -> Self {
        match env::var("CODENEXUS_AI_MODE").as_deref() {
            Ok("disabled") => return Self::Disabled,
            Ok("remote") => {
                let (Ok(base), Ok(token)) =
                    (env::var("CODENEXUS_AI_URL"), env::var("CODENEXUS_AI_TOKEN"))
                else {
                    return Self::Invalid;
                };
                if RemoteAiClient::endpoint(&base).is_err() || !valid_ai_token(&token) {
                    return Self::Invalid;
                }
                return Self::Configured(Arc::new(AiEndpointConfig {
                    model: "codenexus-ai".to_owned(),
                    backend: Backend::Remote { base, token },
                }));
            }
            Ok("local") | Err(env::VarError::NotPresent) => (),
            _ => return Self::Invalid,
        }
        let Ok(endpoint) = env_first("CODENEXUS_AI_ENDPOINT", "CODENEXUS_WEB_ANALYSIS_ENDPOINT")
        else {
            return Self::Invalid;
        };
        let Ok(model) = env_first("CODENEXUS_AI_MODEL", "CODENEXUS_WEB_ANALYSIS_MODEL") else {
            return Self::Invalid;
        };
        let Ok(api_key) = env_first("CODENEXUS_AI_API_KEY", "CODENEXUS_WEB_ANALYSIS_API_KEY")
        else {
            return Self::Invalid;
        };
        match (endpoint, model) {
            (Some(endpoint), Some(model)) => Self::Configured(Arc::new(AiEndpointConfig {
                model,
                backend: Backend::Local {
                    endpoint,
                    api_key: api_key.filter(|k| !k.is_empty()),
                },
            })),
            (None, None) if api_key.is_none() => Self::Disabled,
            _ => Self::Invalid,
        }
    }

    pub(super) fn status_json(&self) -> serde_json::Value {
        match self {
            Self::Configured(cfg) => json!({
                "configured": true,
                "status": "ready",
                "model": cfg.model,
                "features": ["classroom_analysis", "problem_draft", "student_hint"],
            }),
            Self::Disabled => json!({
                "configured": false,
                "status": "disabled",
                "model": null,
                "features": ["classroom_analysis", "problem_draft", "student_hint"],
            }),
            Self::Invalid => json!({
                "configured": false,
                "status": "invalid_configuration",
                "model": null,
                "features": ["classroom_analysis", "problem_draft", "student_hint"],
            }),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HintRequest {
    problem_id: String,
    #[serde(default = "default_context")]
    context: String,
    #[serde(default)]
    class_id: Option<String>,
    #[serde(default)]
    assignment_id: Option<String>,
    #[serde(default = "default_level")]
    level: u8,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    code_excerpt: Option<String>,
    #[serde(default)]
    diagnostic: Option<String>,
    #[serde(default)]
    question: Option<String>,
}

fn default_context() -> String {
    "public".to_owned()
}

fn default_level() -> u8 {
    1
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/ai/status", get(ai_status))
        .route("/v2/teacher/ai/problem-draft", post(teacher_problem_draft))
        .route("/v2/ai/hint", post(student_hint))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(middleware::from_fn(browser::no_store))
}

async fn ai_status(
    State(state): State<WebState>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let status = state.ai.status_json();
    state
        .browser
        .dispatch_authenticated(&token, move |_, _| Ok(Json(status).into_response()))
        .await
}

fn provider_error_label(err: ProviderError) -> &'static str {
    match err {
        ProviderError::InvalidConfiguration => "invalid_configuration",
        ProviderError::Transport => "transport",
        ProviderError::Timeout => "timeout",
        ProviderError::HttpStatus(_) => "upstream_http_error",
        ProviderError::InvalidResponse => "invalid_response",
    }
}

async fn teacher_problem_draft(
    State(state): State<WebState>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Json(input) = timeout(
        BODY_TIMEOUT,
        Json::<ProblemDraftRequest>::from_request(request, &state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|err| match err.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })?;
    if input.topic.trim().is_empty()
        || input.topic.chars().count() > 300
        || input.topic.contains('\0')
        || input
            .extra_requirements
            .as_deref()
            .is_some_and(|s| s.chars().count() > 600 || s.contains('\0'))
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let teacher_id = state
        .browser
        .dispatch_authenticated(&token, |_, actor| {
            Ok(if actor.role() == Role::Teacher {
                Ok(actor.id().to_owned())
            } else {
                Err(StatusCode::FORBIDDEN)
            })
        })
        .await??;

    let config = match &state.ai {
        AiProviderConfig::Disabled => {
            return Ok(Json(json!({
                "status": "disabled",
                "message": "服务端尚未配置内置 AI 模型",
            }))
            .into_response());
        }
        AiProviderConfig::Invalid => {
            return Ok(Json(json!({
                "status": "failed",
                "error": "invalid_configuration",
                "message": "AI 模型环境变量配置无效",
            }))
            .into_response());
        }
        AiProviderConfig::Configured(cfg) => cfg.clone(),
    };

    let Ok(permit) = DRAFT_JOBS.try_acquire() else {
        return Ok(Json(json!({
            "status": "failed",
            "error": "busy",
            "message": "当前 AI 出题队列繁忙，请稍后再试",
        }))
        .into_response());
    };

    let model_name = config.model.clone();
    let quota = AiQuota::new(&state, &teacher_id);
    let mut job = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let client = quota.client(&config, DRAFT_TIMEOUT)?;
        generate_problem_draft(client.as_ref(), &input).map_err(AiCallError::Provider)
    });

    let body = match timeout(DRAFT_TIMEOUT, &mut job).await {
        Ok(Ok(Ok(mut draft))) => {
            let prefix = ProblemPrefix::for_difficulty(draft.difficulty);
            if let Ok(next_id) = state
                .browser
                .dispatch(move |store| store.peek_next_problem_id(prefix))
                .await
            {
                draft.suggested_id = next_id;
            }
            json!({
                "status": "ok",
                "model": model_name,
                "draft": draft,
            })
        }
        Ok(Ok(Err(AiCallError::Quota(status)))) => return Err(status),
        Ok(Ok(Err(AiCallError::Provider(err)))) => json!({
            "status": "failed",
            "error": provider_error_label(err),
            "message": "AI 模型生成题目草稿失败，请检查模型服务或重试",
        }),
        Ok(Err(_)) => json!({
            "status": "failed",
            "error": "transport",
            "message": "AI 任务执行中断",
        }),
        Err(_) => {
            job.abort();
            json!({
                "status": "failed",
                "error": "timeout",
                "message": "AI 生成超时（>30s），请精简要求或检查模型响应速度",
            })
        }
    };
    Ok(Json(body).into_response())
}

async fn student_hint(
    State(state): State<WebState>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Json(input) = timeout(
        BODY_TIMEOUT,
        Json::<HintRequest>::from_request(request, &state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|err| match err.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })?;

    // HARD ANTI-CHEAT GATE: AI hints are strictly forbidden in contests.
    if input.context.eq_ignore_ascii_case("contest") {
        let mut response = StatusCode::FORBIDDEN.into_response();
        response
            .extensions_mut()
            .insert(ErrorCode("contest_ai_disabled"));
        return Ok(response);
    }
    if !matches!(input.context.as_str(), "public" | "assignment")
        || input.problem_id.trim().is_empty()
        || input.problem_id.len() > 256
        || input.problem_id.contains('\0')
        || !(1..=3).contains(&input.level)
        || input
            .code_excerpt
            .as_deref()
            .is_some_and(|s| s.len() > 4096 || s.contains('\0'))
        || input
            .diagnostic
            .as_deref()
            .is_some_and(|s| s.len() > 2048 || s.contains('\0'))
        || input
            .question
            .as_deref()
            .is_some_and(|s| s.chars().count() > 500 || s.contains('\0'))
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let ctx_kind = input.context.clone();
    let pid = input.problem_id.clone();
    let cid = input.class_id.clone();
    let aid = input.assignment_id.clone();

    let (actor_id, problem) = match state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            let detail = if ctx_kind == "assignment" {
                let (Some(class_id), Some(assignment_id)) = (cid, aid) else {
                    return Ok(Err((StatusCode::BAD_REQUEST, None)));
                };
                let Some(assign) = store.assignment_detail(actor, &class_id, &assignment_id)?
                else {
                    return Ok(Err((StatusCode::NOT_FOUND, None)));
                };
                let ctx = SubmissionContext::ClassAssignment {
                    class_id,
                    assignment_id,
                };
                store.scoped_problem(actor, &ctx, &assign.problem_id)?
            } else {
                store.public_problem(&pid)?
            };
            let Some(detail) = detail else {
                return Ok(Err((StatusCode::NOT_FOUND, None)));
            };
            // HARD ANTI-CHEAT GATE: block learners from bypassing contest AI bans via context="public".
            if actor.role() != Role::Teacher
                && store.is_problem_in_active_contest(&detail.entry.problem_id)?
            {
                return Ok(Err((StatusCode::FORBIDDEN, Some("contest_ai_disabled"))));
            }
            Ok(Ok((actor.id().to_owned(), detail)))
        })
        .await?
    {
        Ok(pair) => pair,
        Err((status, Some(code))) => {
            let mut response = status.into_response();
            response.extensions_mut().insert(ErrorCode(code));
            return Ok(response);
        }
        Err((status, None)) => return Err(status),
    };

    let config = match &state.ai {
        AiProviderConfig::Disabled => {
            return Ok(Json(json!({
                "status": "disabled",
                "message": "服务端尚未配置内置 AI 模型",
            }))
            .into_response());
        }
        AiProviderConfig::Invalid => {
            return Ok(Json(json!({
                "status": "failed",
                "error": "invalid_configuration",
                "message": "AI 模型环境变量配置无效",
            }))
            .into_response());
        }
        AiProviderConfig::Configured(cfg) => cfg.clone(),
    };

    let Ok(permit) = HINT_JOBS.try_acquire() else {
        return Ok(Json(json!({
            "status": "failed",
            "error": "busy",
            "message": "当前 AI 引导请求较多，请稍后再试",
        }))
        .into_response());
    };

    let prompt_input = StudentHintPromptInput {
        problem_id: problem.entry.problem_id,
        problem_title: problem.entry.title,
        problem_statement: problem.statement,
        difficulty: problem.entry.difficulty.label().0.to_owned(),
        level: input.level,
        language: input.language,
        code_excerpt: input.code_excerpt,
        diagnostic: input.diagnostic,
        question: input.question,
    };
    let model_name = config.model.clone();
    let quota = AiQuota::new(&state, &actor_id);
    let mut job = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let client = quota.client(&config, HINT_TIMEOUT)?;
        generate_student_hint(client.as_ref(), &prompt_input).map_err(AiCallError::Provider)
    });

    let body = match timeout(HINT_TIMEOUT, &mut job).await {
        Ok(Ok(Ok(hint))) => json!({
            "status": "ok",
            "model": model_name,
            "hint": hint,
            "disclaimer": "AI 引导仅提供思路启发与排查建议，不提供直接通过源码。",
        }),
        Ok(Ok(Err(AiCallError::Quota(status)))) => return Err(status),
        Ok(Ok(Err(AiCallError::Provider(err)))) => json!({
            "status": "failed",
            "error": provider_error_label(err),
            "message": "AI 引导生成失败，请稍后重试",
        }),
        Ok(Err(_)) => json!({
            "status": "failed",
            "error": "transport",
            "message": "AI 任务执行中断",
        }),
        Err(_) => {
            job.abort();
            json!({
                "status": "failed",
                "error": "timeout",
                "message": "AI 引导响应超时，请稍后再试",
            })
        }
    };
    Ok(Json(body).into_response())
}

#[cfg(test)]
mod quota_tests {
    use super::*;

    #[test]
    fn daily_limit_defaults_only_when_absent() {
        assert_eq!(daily_request_limit(Err(env::VarError::NotPresent)), Ok(100));
        assert_eq!(daily_request_limit(Ok("0".into())), Ok(0));
        assert_eq!(daily_request_limit(Ok(" 25 ".into())), Ok(25));
        for invalid in ["", "-1", "4294967296", "unlimited"] {
            assert_eq!(
                daily_request_limit(Ok(invalid.into())),
                Err(StatusCode::SERVICE_UNAVAILABLE)
            );
        }
    }

    #[test]
    fn minute_bucket_is_per_account() {
        for _ in 0..8 {
            assert!(allow_ai_user_request("quota-minute-a"));
        }
        assert!(!allow_ai_user_request("quota-minute-a"));
        assert!(allow_ai_user_request("quota-minute-b"));
    }
}
