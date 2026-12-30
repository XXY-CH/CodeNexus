use std::time::Duration;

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
    ai::AiOperation,
    classroom::{
        analyze, ClassroomAggregate, Insight, InsightInput, InsightProvider, InsightResult,
        OpenAiProvider, ProviderError,
    },
    identity::Role,
};
use serde_json::json;
use tokio::{sync::Semaphore, time::timeout};

use super::{ai::AiQuota, browser, teaching, WebState};

const MODEL_TIMEOUT: Duration = AiOperation::Analysis.timeout();
static MODEL_JOBS: Semaphore = Semaphore::const_new(2);

pub(super) type Model = super::ai::AiProviderConfig;

// analyze skips the provider entirely when there is no usable evidence.
struct MeteredProvider {
    inner: OpenAiProvider,
    quota: AiQuota,
}

impl InsightProvider for MeteredProvider {
    fn insights(&self, input: &InsightInput) -> Result<Vec<Insight>, ProviderError> {
        self.quota
            .reserve()
            .map_err(|status| ProviderError::HttpStatus(status.as_u16()))?;
        self.inner.insights(input)
    }
}

impl Model {
    async fn suggest(&self, quota: AiQuota, aggregate: &ClassroomAggregate) -> serde_json::Value {
        let failed = |error| json!(InsightResult::Failed { error });
        let config = match self {
            Self::Disabled => return json!(InsightResult::Disabled),
            Self::Invalid => return failed(ProviderError::InvalidConfiguration),
            Self::Configured(config) => config.clone(),
        };
        let Ok(permit) = MODEL_JOBS.try_acquire() else {
            return json!({"status": "failed", "error": "busy"});
        };
        let aggregate = aggregate.clone();
        let mut job = tokio::task::spawn_blocking(move || {
            // Hold the permit until the blocking work really ends, even if the request times out.
            let _permit = permit;
            let provider = OpenAiProvider::from_backend(config.client(MODEL_TIMEOUT)?);
            let provider = MeteredProvider {
                inner: provider,
                quota,
            };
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

    let (teacher_id, aggregate) = state
        .browser
        .dispatch_authenticated(&token, move |store, actor| {
            if actor.role() != Role::Teacher {
                return Ok(Err(StatusCode::FORBIDDEN));
            }
            Ok(store
                .assignment_aggregate(actor, &class, &assignment)?
                .map(|aggregate| (actor.id().to_owned(), aggregate))
                .ok_or(StatusCode::NOT_FOUND))
        })
        .await??;
    let model = if requested {
        state
            .analysis
            .suggest(AiQuota::new(&state, &teacher_id), &aggregate)
            .await
    } else {
        json!({"status": "not_requested"})
    };
    Ok(Json(json!({"aggregate": aggregate, "model": model})).into_response())
}
