use std::{env, net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    body::to_bytes,
    extract::{Request, State},
    http::{header, StatusCode},
    routing::{get, post},
    Router,
};
use codenexus_core::{
    ai::{valid_ai_token, AiBackend, AiChatClient, AiRequest},
    classroom::ProviderError,
};
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};

struct Service {
    authorization: String,
    endpoint: String,
    model: String,
    key: Option<String>,
    jobs: Arc<Semaphore>,
}

impl Service {
    fn client(&self, budget: Duration) -> Result<AiChatClient, ProviderError> {
        AiChatClient::new(&self.endpoint, &self.model, self.key.as_deref(), budget)
    }
}

async fn chat(State(service): State<Arc<Service>>, request: Request) -> Result<String, StatusCode> {
    let mut auth = request.headers().get_all(header::AUTHORIZATION).iter();
    if auth.next().map(|v| v.as_bytes()) != Some(service.authorization.as_bytes())
        || auth.next().is_some()
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let permit = service
        .jobs
        .clone()
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let body = timeout(
        Duration::from_secs(5),
        to_bytes(request.into_body(), 256 * 1024),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let input: AiRequest = serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
    let budget = input.operation.timeout();
    let job = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        service
            .client(budget)?
            .complete(input.operation, input.payload.into())
    });
    timeout(budget, job)
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|error| match error {
            ProviderError::Timeout => StatusCode::GATEWAY_TIMEOUT,
            ProviderError::InvalidResponse => StatusCode::UNPROCESSABLE_ENTITY,
            _ => StatusCode::BAD_GATEWAY,
        })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind: SocketAddr = match env::var("CODENEXUS_AI_BIND") {
        Ok(value) => value.parse()?,
        Err(env::VarError::NotPresent) => "127.0.0.1:8085".parse()?,
        Err(_) => return Err("invalid CODENEXUS_AI_BIND".into()),
    };
    if !bind.ip().is_loopback() {
        return Err("AI requires a loopback bind".into());
    }
    let token = env::var("CODENEXUS_AI_TOKEN").map_err(|_| "missing AI token")?;
    let key = match env::var("CODENEXUS_AI_API_KEY") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(_) => return Err("invalid model credential".into()),
    };
    if !valid_ai_token(&token) || key.as_ref() == Some(&token) {
        return Err("invalid or reused AI token".into());
    }
    let service = Arc::new(Service {
        authorization: format!("Bearer {token}"),
        endpoint: env::var("CODENEXUS_AI_ENDPOINT").map_err(|_| "missing model endpoint")?,
        model: env::var("CODENEXUS_AI_MODEL").map_err(|_| "missing model name")?,
        key,
        jobs: Arc::new(Semaphore::new(4)),
    });
    let check = service.clone();
    tokio::task::spawn_blocking(move || check.client(Duration::from_secs(10)).map(drop)).await??;
    let app = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/chat", post(chat))
        .with_state(service);
    axum::serve(TcpListener::bind(bind).await?, app)
        .with_graceful_shutdown(codenexus_core::runtime::shutdown_signal())
        .await?;
    Ok(())
}
