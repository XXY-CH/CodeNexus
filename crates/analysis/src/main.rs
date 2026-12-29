use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, FromRequest, Request, State},
    http::{header, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use codenexus_analysis::protocol::{self as analysis, Comparison, Job, Scan};
use sha2::{Digest, Sha256};
use std::{
    env,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};

#[derive(Clone)]
struct Service {
    credential: [u8; 32],
    slots: Arc<Semaphore>,
    budget: Duration,
}

impl Service {
    fn authorized(&self, headers: &HeaderMap) -> bool {
        let mut values = headers.get_all(header::AUTHORIZATION).iter();
        let Some(token) = values
            .next()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
        else {
            return false;
        };
        let actual = Sha256::digest(token.as_bytes());
        let mut diff = 0u8;
        for (&a, &b) in actual.iter().zip(&self.credential) {
            diff |= std::hint::black_box(a ^ b);
        }
        values.next().is_none() && std::hint::black_box(diff) == 0
    }
}

async fn execute<J: Job>(
    State(service): State<Service>,
    request: Request,
) -> Result<Json<J::Output>, StatusCode> {
    if !service.authorized(request.headers()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let permit = service
        .slots
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let deadline = Instant::now() + service.budget;
    timeout(service.budget, async move {
        let bytes = Bytes::from_request(request, &())
            .await
            .map_err(|e| e.status())?;
        tokio::task::spawn_blocking(move || {
            // Timed-out or disconnected jobs still count until their CPU work ends.
            let _permit = permit;
            let input: J = serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
            if !input.valid() {
                return Err(StatusCode::BAD_REQUEST);
            }
            input
                .compute(Some(deadline))
                .filter(|_| Instant::now() < deadline)
                .map(Json)
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
}

fn router(service: Service) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::OK }))
        .route(
            Scan::PATH,
            post(execute::<Scan>).layer(DefaultBodyLimit::max(Scan::BODY_LIMIT)),
        )
        .route(
            Comparison::PATH,
            post(execute::<Comparison>).layer(DefaultBodyLimit::max(Comparison::BODY_LIMIT)),
        )
        .with_state(service)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let address: SocketAddr = match env::var("CODENEXUS_ANALYSIS_BIND") {
        Err(env::VarError::NotPresent) => "127.0.0.1:8084".parse()?,
        value => value?.parse()?,
    };
    if !address.ip().is_loopback()
        && env::var("CODENEXUS_ANALYSIS_ALLOW_NON_LOOPBACK").as_deref() != Ok("1")
    {
        return Err("non-loopback bind requires CODENEXUS_ANALYSIS_ALLOW_NON_LOOPBACK=1".into());
    }
    let concurrency: usize = match env::var("CODENEXUS_ANALYSIS_CONCURRENCY") {
        Err(env::VarError::NotPresent) => 2,
        value => value?.parse()?,
    };
    if !(1..=32).contains(&concurrency) {
        return Err("CODENEXUS_ANALYSIS_CONCURRENCY must be 1..=32".into());
    }
    let service = Service {
        credential: Sha256::digest(analysis::token()?).into(),
        slots: Arc::new(Semaphore::new(concurrency)),
        budget: analysis::timeout()?,
    };
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let shutdown = async move {
        #[cfg(unix)]
        tokio::select! {
            _ = terminate.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    };
    axum::serve(TcpListener::bind(address).await?, router(service))
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use codenexus_analysis::{client::Backend, plagiarism::PlagiarismScanReport};
    use serde_json::{json, Value};

    const TOKEN: &str = "test-only-analysis-service-credential";
    static CLIENT_SLOTS: Semaphore = Semaphore::const_new(8);

    fn fixture() -> Value {
        let source = "fn main() { let mut n = 2; while n > 0 { n -= 1; } }";
        json!({"set": {"problem_id":"p", "total_students":2, "truncated":false, "snapshots":[
            {"learner_id":"a", "submission_id":"1", "lang_str":"rust", "source":source},
            {"learner_id":"b", "submission_id":"2", "lang_str":"rust", "source":source}
        ]}, "min_coverage":0.35})
    }

    fn service() -> Service {
        Service {
            credential: Sha256::digest(TOKEN).into(),
            slots: Arc::new(Semaphore::new(1)),
            budget: Duration::from_secs(2),
        }
    }

    async fn serve(app: Router) -> reqwest::Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}{}", analysis::PATH).parse().unwrap()
    }

    async fn run(backend: Backend) -> Result<PlagiarismScanReport, StatusCode> {
        backend
            .run(
                serde_json::from_value::<Scan>(fixture()).unwrap(),
                CLIENT_SLOTS.try_acquire().unwrap(),
            )
            .await
    }

    fn comparison() -> Comparison {
        let reference = json!({"language":"python3", "source":"
def score(values):
    total = 0
    largest = 0
    for i in range(len(values)):
        current = values[i] * 2
        if current > largest:
            largest += current
        total += current - largest
    return total + largest
"});
        serde_json::from_value(json!({"left":[reference], "right":[reference]})).unwrap()
    }

    #[tokio::test]
    async fn comparisons_share_admission_and_enforce_reference_limits() {
        let state = service();
        let url = serve(router(state.clone()))
            .await
            .join(Comparison::PATH)
            .unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let post = || client.post(url.clone()).bearer_auth(TOKEN);
        let permit = state.slots.acquire().await.unwrap();
        assert_eq!(client.post(url.clone()).send().await.unwrap().status(), 401);
        assert_eq!(
            post().json(&comparison()).send().await.unwrap().status(),
            503
        );
        drop(permit);
        let valid = serde_json::to_value(comparison()).unwrap();
        let reference = valid["left"][0].clone();
        for body in [
            json!({"left":[], "right":[], "problem_id":"p"}),
            json!({"left":vec![reference; 5], "right":[]}),
            json!({"left":[], "right":[{"language":"cpp", "source":"x".repeat(65537)}]}),
            json!({"left":[], "right":[{"language":"cpp", "source":" "}]}),
            json!({"left":[], "right":[{"language":"cpp", "source":"x\0"}]}),
        ] {
            assert_eq!(post().json(&body).send().await.unwrap().status(), 400);
        }
        assert_eq!(
            post()
                .body(vec![0; Comparison::BODY_LIMIT + 1])
                .send()
                .await
                .unwrap()
                .status(),
            413
        );
        assert!(comparison().compute(Some(Instant::now())).is_none());
    }

    #[tokio::test]
    async fn comparison_deadline_returns_unavailable() {
        let mut state = service();
        state.budget = Duration::from_nanos(1);
        let url = serve(router(state)).await.join(Comparison::PATH).unwrap();
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(url)
            .bearer_auth(TOKEN)
            .json(&comparison())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn comparison_rejects_inconsistent_remote_evidence() {
        let report = comparison().compute(None).unwrap();
        assert!(comparison().matches_report(&report));
        let mut wrong = report.clone();
        wrong.comparable_pairs = 0;
        assert!(!comparison().matches_report(&wrong));
        let mut wrong = report.clone();
        wrong.best_match.as_mut().unwrap().ordered_coverage = 1.1;
        assert!(!comparison().matches_report(&wrong));
        let mut wrong = report;
        wrong.best_match.as_mut().unwrap().right_index = 1;
        let app = Router::new().route(Comparison::PATH, post(move || async move { Json(wrong) }));
        let backend =
            Backend::remote(serve(app).await, TOKEN.into(), Duration::from_secs(2)).unwrap();
        let result = backend
            .run(comparison(), CLIENT_SLOTS.try_acquire().unwrap())
            .await;
        assert_eq!(result.unwrap_err(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn defaults_to_local_and_remote_matches_report() {
        let default = Backend::configured(Err(env::VarError::NotPresent)).unwrap();
        assert!(matches!(default, Backend::Local));
        let local = run(default).await.unwrap();
        assert_eq!(local.pairs.len(), 1);
        let url = serve(router(service())).await;
        let backend = Backend::remote(url, TOKEN.into(), Duration::from_secs(2)).unwrap();
        let remote = run(backend).await.unwrap();
        assert_eq!(
            serde_json::to_value(local).unwrap(),
            serde_json::to_value(remote).unwrap()
        );
        for mode in ["off", "invalid"] {
            assert!(matches!(
                Backend::configured(Ok(mode.into())),
                Err(StatusCode::SERVICE_UNAVAILABLE)
            ));
        }
    }

    #[tokio::test]
    async fn authenticates_before_admission_and_rejects_non_snapshot_inputs() {
        let state = service();
        let url = serve(router(state.clone())).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let post = || client.post(url.clone()).bearer_auth(TOKEN);
        let permit = state.slots.acquire().await.unwrap();
        assert_eq!(client.post(url.clone()).send().await.unwrap().status(), 401);
        assert_eq!(
            post().bearer_auth(TOKEN).send().await.unwrap().status(),
            401
        );
        assert_eq!(post().send().await.unwrap().status(), 503);
        drop(permit);
        let mut extra = fixture();
        extra["scope"] = json!("contest");
        let mut large = fixture();
        large["set"]["snapshots"][0]["source"] = json!("x".repeat(65537));
        let mut duplicate = fixture();
        duplicate["set"]["snapshots"][0]["learner_id"] = json!("b");
        let mut many = fixture();
        many["set"]["total_students"] = json!(61);
        many["set"]["snapshots"] = Value::Array((0..61).map(|i| json!({"learner_id":i.to_string(),"submission_id":i.to_string(),"lang_str":"go","source":"x"})).collect());
        for body in [extra, large, duplicate, many] {
            assert_eq!(post().json(&body).send().await.unwrap().status(), 400);
        }
        assert_eq!(
            post()
                .body(vec![0u8; analysis::MAX_BODY + 1])
                .send()
                .await
                .unwrap()
                .status(),
            413
        );
    }

    #[tokio::test]
    async fn expired_scan_returns_no_partial_report() {
        let mut state = service();
        state.budget = Duration::from_nanos(1);
        let url = serve(router(state)).await;
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(url)
            .bearer_auth(TOKEN)
            .json(&fixture())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let input: analysis::Scan = serde_json::from_value(fixture()).unwrap();
        assert!(input
            .set
            .compute_until(input.min_coverage, Instant::now())
            .is_none());
    }

    #[tokio::test]
    async fn remote_failures_never_run_local() {
        let wrong = run(Backend::Local).await.unwrap();
        let mut wrong = serde_json::to_value(wrong).unwrap();
        wrong["pairs"][0]["left_excerpt"] = json!("foreign source");
        for app in [
            Router::new().route(analysis::PATH, post(|| async { StatusCode::UNAUTHORIZED })),
            Router::new().route(analysis::PATH, post(|| async { "invalid" })),
            Router::new().route(
                analysis::PATH,
                post(|| async { "x".repeat(1024 * 1024 + 1) }),
            ),
            Router::new().route(analysis::PATH, post(move || async move { Json(wrong) })),
            Router::new().route(
                analysis::PATH,
                post(|| async { tokio::time::sleep(Duration::from_secs(3)).await }),
            ),
        ] {
            let backend =
                Backend::remote(serve(app).await, TOKEN.into(), Duration::from_millis(500))
                    .unwrap();
            let result = run(backend).await;
            assert_eq!(result.unwrap_err(), StatusCode::SERVICE_UNAVAILABLE);
        }
    }
}
