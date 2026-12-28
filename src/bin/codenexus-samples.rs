//! Loopback-only execution and owner-scoped retrieval of public sample runs.
use std::{
    collections::HashSet,
    env,
    error::Error,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    body::to_bytes,
    extract::{ConnectInfo, Path, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use codenexus_core::{
    ide::{IdeError, JobReceipt, Language, MAX_PUBLIC_SAMPLE_BYTES, MAX_SOURCE_BYTES},
    identity::{Principal, Role},
    judging::SubmissionContext,
    runtime::{
        runner::{validate_cpp_image, validate_docker_image, SampleExecution},
        store::{CustomSampleRequest, SampleRequest, Store},
        Result,
    },
};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    task,
    time::timeout,
};
use tracing::error;

const BODY_LIMIT: usize = 400 * 1024;
const BODY_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(35);
const SESSION: &str = "x-codenexus-session";
const TOKEN_DOMAIN: &[u8] = b"codenexus-samples-token-v1:";
const MAX_ID_BYTES: usize = 4096;

type HttpResult<T> = std::result::Result<T, StatusCode>;

struct Service {
    credential: [u8; 32],
    database: String,
    db_slots: Arc<Semaphore>,
    db_pool: Arc<Mutex<Vec<Store>>>,
    request_slots: Semaphore,
    execution_slots: Arc<Semaphore>,
    active_accounts: Arc<Mutex<HashSet<String>>>,
    python: Option<String>,
    cpp: Option<String>,
    c11: Option<String>,
    java: Option<String>,
    rust: Option<String>,
    go: Option<String>,
    nodejs: Option<String>,
    pypy3: Option<String>,
}

fn credential_digest(token: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(TOKEN_DOMAIN);
    hasher.update(token.as_bytes());
    hasher.finalize().into()
}

fn ct_eq_32(actual: &[u8; 32], expected: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (&a, &b) in actual.iter().zip(expected.iter()) {
        diff |= std::hint::black_box(a ^ b);
    }
    std::hint::black_box(diff) == 0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunInput {
    problem_id: String,
    revision: String,
    #[serde(default)]
    sample_id: Option<String>,
    #[serde(default)]
    custom_input: Option<String>,
    #[serde(default)]
    custom_expected: Option<String>,
    language: RunLanguage,
    source: String,
    scope: Scope,
}

#[derive(Clone, Copy, Deserialize)]
enum RunLanguage {
    #[serde(rename = "python3")]
    Python3,
    #[serde(rename = "cpp")]
    Cpp,
    #[serde(rename = "c11")]
    C11,
    #[serde(rename = "cpp20")]
    Cpp20,
    #[serde(rename = "java")]
    Java,
    #[serde(rename = "rust")]
    Rust,
    #[serde(rename = "go")]
    Go,
    #[serde(rename = "nodejs")]
    NodeJs,
    #[serde(rename = "pypy3")]
    PyPy3,
}

impl RunLanguage {
    fn core(self) -> Language {
        match self {
            Self::Python3 => Language::Python3,
            Self::Cpp => Language::Cpp,
            Self::C11 => Language::C11,
            Self::Cpp20 => Language::Cpp20,
            Self::Java => Language::Java,
            Self::Rust => Language::Rust,
            Self::Go => Language::Go,
            Self::NodeJs => Language::NodeJs,
            Self::PyPy3 => Language::PyPy3,
        }
    }

    fn name(self) -> &'static str {
        self.core().as_str()
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Scope {
    Practice {},
    Assignment {
        class_id: String,
        assignment_id: String,
    },
    Contest {
        contest_id: String,
    },
}

impl Scope {
    fn context(self) -> HttpResult<SubmissionContext> {
        match self {
            Self::Practice {} => Ok(SubmissionContext::PublicPractice),
            Self::Assignment {
                class_id,
                assignment_id,
            } if identifier(&class_id) && identifier(&assignment_id) => {
                Ok(SubmissionContext::ClassAssignment {
                    class_id,
                    assignment_id,
                })
            }
            Self::Contest { contest_id } if identifier(&contest_id) => {
                Ok(SubmissionContext::Contest { contest_id })
            }
            _ => Err(StatusCode::BAD_REQUEST),
        }
    }
}

fn identifier(value: &str) -> bool {
    value.len() <= MAX_ID_BYTES && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

struct Execution {
    id: String,
    accounts: Arc<Mutex<HashSet<String>>>,
    _slot: OwnedSemaphorePermit,
}

impl Drop for Execution {
    fn drop(&mut self) {
        self.accounts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.id);
    }
}

impl Service {
    fn authorize(&self, peer: SocketAddr, headers: &HeaderMap) -> HttpResult<String> {
        let authenticated = single_header(headers, header::AUTHORIZATION.as_str())
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|token| ct_eq_32(&credential_digest(token), &self.credential));
        if !peer.ip().is_loopback() || !authenticated {
            return Err(StatusCode::UNAUTHORIZED);
        }
        single_header(headers, SESSION)
            .and_then(|value| value.to_str().ok())
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or(StatusCode::UNAUTHORIZED)
    }

    fn reserve_execution(&self, principal: &Principal) -> HttpResult<Execution> {
        let mut active = self
            .active_accounts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if active.contains(principal.id()) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let slot = self
            .execution_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let id = principal.id().to_owned();
        active.insert(id.clone());
        Ok(Execution {
            id,
            accounts: self.active_accounts.clone(),
            _slot: slot,
        })
    }

    fn image(&self, language: RunLanguage) -> Option<&str> {
        match language {
            RunLanguage::Python3 => self.python.as_deref(),
            RunLanguage::Cpp | RunLanguage::Cpp20 => self.cpp.as_deref(),
            RunLanguage::C11 => self.c11.as_deref().or(self.cpp.as_deref()),
            RunLanguage::Java => self.java.as_deref(),
            RunLanguage::Rust => self.rust.as_deref(),
            RunLanguage::Go => self.go.as_deref(),
            RunLanguage::NodeJs => self.nodejs.as_deref(),
            RunLanguage::PyPy3 => self.pypy3.as_deref(),
        }
    }

    async fn database<T: Send + 'static>(
        &self,
        wait_for_slot: bool,
        operation: impl FnOnce(&mut Store) -> HttpResult<T> + Send + 'static,
    ) -> HttpResult<T> {
        let slots = self.db_slots.clone();
        let slot = if wait_for_slot {
            // Only already-admitted executions wait to persist their results.
            slots
                .acquire_owned()
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        } else {
            slots
                .try_acquire_owned()
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        };
        let database = self.database.clone();
        let pool = self.db_pool.clone();
        task::spawn_blocking(move || {
            let _slot = slot;
            let pooled = pool
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .pop();
            let mut store = match pooled {
                Some(store) => store,
                None => Store::connect_for_reads(&database).map_err(backend_error)?,
            };
            let outcome = operation(&mut store);
            if !matches!(outcome, Err(StatusCode::SERVICE_UNAVAILABLE)) {
                pool.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(store);
            }
            outcome
        })
        .await
        .map_err(backend_error)?
    }
}

fn single_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a HeaderValue> {
    let values = headers.get_all(name);
    let mut values = values.iter();
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn backend_error(error: impl std::fmt::Display) -> StatusCode {
    error!("sample service error: {error}");
    StatusCode::SERVICE_UNAVAILABLE
}

fn authenticated(store: &mut Store, token: &str) -> HttpResult<Principal> {
    let principal = store
        .session_principal(token)
        .map_err(backend_error)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if !matches!(principal.role(), Role::Student | Role::Teacher) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(principal)
}

fn preparation_error(error: codenexus_core::runtime::RuntimeError) -> StatusCode {
    match error.downcast_ref::<IdeError>() {
        Some(IdeError::UnknownSample) => StatusCode::NOT_FOUND,
        Some(IdeError::InvalidSample) => StatusCode::BAD_REQUEST,
        Some(IdeError::LanguageDisabled) => StatusCode::UNPROCESSABLE_ENTITY,
        Some(IdeError::EmptySource) => StatusCode::BAD_REQUEST,
        Some(IdeError::SourceTooLarge) => StatusCode::PAYLOAD_TOO_LARGE,
        _ => backend_error(error),
    }
}

fn new_receipt() -> Result<JobReceipt> {
    let mut id = [0; 24];
    OsRng.try_fill_bytes(&mut id)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(JobReceipt::new(
        URL_SAFE_NO_PAD.encode(id),
        i64::try_from(now.as_secs())?,
    )?)
}

async fn run(
    State(service): State<Arc<Service>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
) -> HttpResult<Response> {
    let token = service.authorize(peer, request.headers())?;
    let _admission = service
        .request_slots
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let body = timeout(BODY_TIMEOUT, to_bytes(request.into_body(), BODY_LIMIT))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|error| {
            if error
                .source()
                .is_some_and(|source| source.is::<http_body_util::LengthLimitError>())
            {
                StatusCode::PAYLOAD_TOO_LARGE
            } else {
                StatusCode::BAD_REQUEST
            }
        })?;
    let input: RunInput = serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
    if !identifier(&input.problem_id) || !identifier(&input.revision) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let is_custom = input.custom_input.is_some();
    if is_custom {
        if input
            .custom_input
            .as_deref()
            .is_some_and(|s| s.len() > MAX_PUBLIC_SAMPLE_BYTES)
            || input
                .custom_expected
                .as_deref()
                .is_some_and(|s| s.len() > MAX_PUBLIC_SAMPLE_BYTES)
        {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
    } else if !input.sample_id.as_deref().is_some_and(identifier) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let scope = input.scope.context()?;
    if input.source.len() > MAX_SOURCE_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let receipt = new_receipt().map_err(backend_error)?;
    let prepare_service = service.clone();
    let result = timeout(REQUEST_TIMEOUT, async {
        let (prepared, image, python_image, admission) = service
            .database(false, move |store| {
                let principal = authenticated(store, &token)?;
                let image = prepare_service
                    .image(input.language)
                    .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
                let enabled = store.enabled_judge_languages().map_err(backend_error)?;
                if !enabled.contains(&input.language.name()) {
                    return Err(StatusCode::UNPROCESSABLE_ENTITY);
                }
                let language = input.language.core();
                let admission = prepare_service.reserve_execution(&principal)?;
                let prepared = if let Some(custom_input) = input.custom_input {
                    store
                        .prepare_custom_sample(
                            &principal,
                            &scope,
                            &[language],
                            CustomSampleRequest {
                                problem_id: &input.problem_id,
                                revision: &input.revision,
                                custom_input,
                                custom_expected: input.custom_expected.filter(|s| !s.is_empty()),
                                language,
                                source: input.source,
                                receipt,
                            },
                        )
                        .map_err(preparation_error)?
                        .ok_or(StatusCode::NOT_FOUND)?
                } else {
                    store
                        .prepare_scoped_sample(
                            &principal,
                            &scope,
                            &[language],
                            SampleRequest {
                                problem_id: &input.problem_id,
                                revision: &input.revision,
                                sample_id: input.sample_id.as_deref().unwrap_or_default(),
                                language,
                                source: input.source,
                                receipt,
                            },
                        )
                        .map_err(preparation_error)?
                        .ok_or(StatusCode::NOT_FOUND)?
                };
                let python_image = prepare_service.python.clone();
                if prepared.requires_python_judge() && python_image.is_none() {
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                Ok((prepared, image.to_owned(), python_image, admission))
            })
            .await?;
        // Keep ownership of the execution slot through cleanup and persistence,
        // even if the gateway stops waiting for the result.
        let service = service.clone();
        task::spawn(async move {
            let completed = task::spawn_blocking(move || {
                prepared.execute_with_python(&image, python_image.as_deref())
            })
            .await
            .map_err(backend_error)?
            .map_err(backend_error)?;
            service
                .database(true, move |store| {
                    let _admission = admission;
                    store
                        .save_sample_result(&completed)
                        .map_err(backend_error)?;
                    Ok(Json(completed.feedback()).into_response())
                })
                .await
        })
        .await
        .map_err(backend_error)?
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    result
}

async fn result(
    State(service): State<Arc<Service>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(job_id): Path<String>,
    request: Request,
) -> HttpResult<Json<SampleExecution>> {
    let token = service.authorize(peer, request.headers())?;
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    timeout(
        REQUEST_TIMEOUT,
        service.database(false, move |store| {
            let principal = authenticated(store, &token)?;
            if job_id.len() != 32 || URL_SAFE_NO_PAD.decode(&job_id).is_err() {
                return Err(StatusCode::NOT_FOUND);
            }
            store
                .sample_result(&principal, &job_id)
                .map_err(backend_error)?
                .map(Json)
                .ok_or(StatusCode::NOT_FOUND)
        }),
    )
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
}

async fn response_policy(request: Request, next: axum::middleware::Next) -> Response {
    let mut response = next.run(request).await.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn optional_env(name: &str) -> Result<Option<String>> {
    match env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Ok(_) | Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn capacity(name: &str, default: usize) -> Result<usize> {
    let count = optional_env(name)?
        .map(|value| value.parse::<usize>())
        .transpose()?
        .unwrap_or(default);
    if !(1..=64).contains(&count) {
        return Err(format!("{name} must be between 1 and 64").into());
    }
    Ok(count)
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize tracing subscriber with environment filter
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let address: SocketAddr = optional_env("CODENEXUS_SAMPLES_ADDR")?
        .unwrap_or_else(|| "127.0.0.1:3013".into())
        .parse()?;
    if !address.ip().is_loopback() {
        return Err("CODENEXUS_SAMPLES_ADDR must be a loopback socket address".into());
    }
    let secret = env::var("CODENEXUS_SAMPLES_TOKEN")?;
    if !(32..=256).contains(&secret.len()) || !secret.bytes().all(|byte| (33..=126).contains(&byte))
    {
        return Err(
            "CODENEXUS_SAMPLES_TOKEN must contain 32 to 256 visible ASCII bytes without spaces"
                .into(),
        );
    }
    let database = env::var("CODENEXUS_DATABASE_URL")?;
    let python = optional_env("CODENEXUS_PYTHON_IMAGE")?;
    if let Some(image) = &python {
        validate_docker_image(image)?;
    }
    let cpp = optional_env("CODENEXUS_CPP_IMAGE")?;
    if let Some(image) = &cpp {
        validate_cpp_image(image)?;
    }
    let c11 = optional_env("CODENEXUS_C_IMAGE")?;
    if let Some(image) = &c11 {
        validate_cpp_image(image)?;
    }
    let java = optional_env("CODENEXUS_JAVA_IMAGE")?;
    if let Some(image) = &java {
        validate_docker_image(image)?;
    }
    let rust = optional_env("CODENEXUS_RUST_IMAGE")?;
    if let Some(image) = &rust {
        validate_docker_image(image)?;
    }
    let go = optional_env("CODENEXUS_GO_IMAGE")?;
    if let Some(image) = &go {
        validate_docker_image(image)?;
    }
    let nodejs = optional_env("CODENEXUS_NODE_IMAGE")?;
    if let Some(image) = &nodejs {
        validate_docker_image(image)?;
    }
    let pypy3 = optional_env("CODENEXUS_PYPY_IMAGE")?;
    if let Some(image) = &pypy3 {
        validate_docker_image(image)?;
    }
    let db_slots = capacity("CODENEXUS_SAMPLES_DB_CONCURRENCY", 4)?;
    let execution_slots = capacity("CODENEXUS_SAMPLES_CONCURRENCY", 2)?;
    let service = Arc::new(Service {
        credential: credential_digest(&secret),
        database,
        db_slots: Arc::new(Semaphore::new(db_slots)),
        db_pool: Arc::new(Mutex::new(Vec::with_capacity(db_slots))),
        request_slots: Semaphore::new(db_slots + execution_slots),
        execution_slots: Arc::new(Semaphore::new(execution_slots)),
        active_accounts: Arc::new(Mutex::new(HashSet::new())),
        python,
        cpp,
        c11,
        java,
        rust,
        go,
        nodejs,
        pypy3,
    });
    let app = Router::new()
        .route("/v2/sample-runs", post(run))
        .route("/v2/sample-runs/{job_id}", get(result))
        .layer(axum::middleware::from_fn(response_policy))
        .with_state(service);
    let reaper_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    codenexus_core::runtime::runner::spawn_container_reaper(60, 120, Arc::clone(&reaper_stop));
    let listener = tokio::net::TcpListener::bind(address).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(codenexus_core::runtime::shutdown_signal())
    .await?;
    reaper_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_digest_comparison_and_domain_separation() {
        let a = credential_digest("alpha-secret-token-with-sufficient-length");
        let b = credential_digest("alpha-secret-token-with-sufficient-length");
        let c = credential_digest("beta-secret-token-with-sufficient-length");
        let raw_sha256: [u8; 32] =
            Sha256::digest(b"alpha-secret-token-with-sufficient-length").into();
        assert!(ct_eq_32(&a, &b));
        assert!(!ct_eq_32(&a, &c));
        assert!(!ct_eq_32(&a, &raw_sha256));
    }

    #[test]
    fn identifier_rejects_control_chars_and_oversized_values() {
        assert!(identifier("problem-1"));
        assert!(!identifier(""));
        assert!(!identifier("   "));
        assert!(!identifier("bad\nid"));
        assert!(!identifier("bad\0id"));
        assert!(!identifier(&"a".repeat(MAX_ID_BYTES + 1)));
    }
}
