use std::{env, sync::Arc, time::Duration};

use axum::{
    body::to_bytes,
    extract::{rejection::PathRejection, Path, Request, State},
    http::{Method, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use codenexus_core::{
    classroom::{analyze, ClassroomAggregate, InsightResult, OpenAiProvider, ProviderError},
    identity::Role,
};
use serde_json::json;
use tokio::{sync::Semaphore, time::timeout};

use super::{browser, teaching, WebState};

const MODEL_TIMEOUT: Duration = Duration::from_secs(10);
static MODEL_JOBS: Semaphore = Semaphore::const_new(2);

#[derive(Clone)]
pub(super) enum Model {
    Disabled,
    Invalid,
    Configured(Arc<ModelConfig>),
}

pub(super) struct ModelConfig {
    endpoint: String,
    model: String,
    api_key: Option<String>,
}

impl Model {
    pub(super) fn from_env() -> Self {
        let endpoint = env::var("CODENEXUS_WEB_ANALYSIS_ENDPOINT")
            .or_else(|_| env::var("CODENEXUS_AI_ENDPOINT"));
        let model = env::var("CODENEXUS_WEB_ANALYSIS_MODEL")
            .or_else(|_| env::var("CODENEXUS_AI_MODEL"));
        let api_key = match env::var("CODENEXUS_WEB_ANALYSIS_API_KEY") {
            Ok(value) => Some(value),
            Err(env::VarError::NotPresent) => match env::var("CODENEXUS_AI_API_KEY") {
                Ok(value) => Some(value),
                Err(env::VarError::NotPresent) => None,
                Err(env::VarError::NotUnicode(_)) => return Self::Invalid,
            },
            Err(env::VarError::NotUnicode(_)) => return Self::Invalid,
        };
        let api_key = api_key.filter(|k| !k.is_empty());
        match (endpoint, model) {
            (Ok(endpoint), Ok(model)) => Self::Configured(Arc::new(ModelConfig {
                endpoint,
                model,
                api_key,
            })),
            (Err(env::VarError::NotPresent), Err(env::VarError::NotPresent))
                if api_key.is_none() =>
            {
                Self::Disabled
            }
            _ => Self::Invalid,
        }
    }

    async fn suggest(self, aggregate: &ClassroomAggregate) -> serde_json::Value {
        let failed = |error| json!(InsightResult::Failed { error });
        let config = match self {
            Self::Disabled => return json!(InsightResult::Disabled),
            Self::Invalid => return failed(ProviderError::InvalidConfiguration),
            Self::Configured(config) => config,
        };
        let Ok(permit) = MODEL_JOBS.try_acquire() else {
            return json!({"status": "failed", "error": "busy"});
        };
        let aggregate = aggregate.clone();
        let mut job = tokio::task::spawn_blocking(move || {
            // Hold the permit until the blocking work really ends, even if the request times out.
            let _permit = permit;
            let provider = OpenAiProvider::new(
                &config.endpoint,
                &config.model,
                config.api_key.as_deref(),
                MODEL_TIMEOUT,
            )?;
            Ok::<_, ProviderError>(analyze(aggregate, Some(&provider)).model)
        });
        match timeout(MODEL_TIMEOUT, &mut job).await {
            Ok(Ok(Ok(model))) => json!(model),
            Ok(Ok(Err(error))) => failed(error),
            Ok(Err(_)) => failed(ProviderError::Transport),
            Err(_) => {
                job.abort();
                failed(ProviderError::Timeout)
            }
        }
    }
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route(
            "/v2/classes/{class}/assignments/{assignment}/analysis",
            get(analysis).post(analysis),
        )
        .route_layer(middleware::from_fn(browser::no_store))
}

async fn analysis(
    State(state): State<WebState>,
    path: Result<Path<(String, String)>, PathRejection>,
    request: Request,
) -> Result<Response, StatusCode> {
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let Path((class, assignment)) = path.map_err(|_| StatusCode::BAD_REQUEST)?;
    if request.uri().query().is_some()
        || !teaching::valid_escapes(request.uri().path())
        || ![&class, &assignment]
            .into_iter()
            .all(|id| teaching::valid_id(id, teaching::MAX_ID_BYTES))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let requested = request.method() == Method::POST;
    if requested {
        let empty_body = timeout(Duration::from_secs(5), to_bytes(request.into_body(), 1))
            .await
            .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
            .is_ok_and(|bytes| bytes.is_empty());
        if !empty_body {
            return Err(StatusCode::BAD_REQUEST);
        }
    }

    let aggregate = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if actor.role() != Role::Teacher {
                return Ok(Err(StatusCode::FORBIDDEN));
            }
            Ok(store
                .assignment_aggregate(actor, &class, &assignment)?
                .ok_or(StatusCode::NOT_FOUND))
        })
        .await??;
    let model = if requested {
        state.analysis.suggest(&aggregate).await
    } else {
        json!({"status": "not_requested"})
    };
    Ok(Json(json!({"aggregate": aggregate, "model": model})).into_response())
}
