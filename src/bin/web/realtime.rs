//! Real-time Server-Sent Events (SSE) submission status stream & Prometheus `/metrics`.

use std::{
    convert::Infallible,
    pin::Pin,
    sync::atomic::{AtomicU64, Ordering},
    task::{Context, Poll},
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    extract::{ConnectInfo, Path, Request, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bytes::Bytes;
use codenexus_core::runtime::poll::PollOutcome;
use http_body::{Body as HttpBody, Frame};
use serde_json::json;
use tokio::sync::{mpsc, Semaphore};

use super::{browser, feature_service::FeatureState, PeerAddr, WebState};

const MAX_CONCURRENT_SSE: usize = 512;
const SSE_MAX_DURATION: Duration = Duration::from_secs(90);
const SSE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

static SSE_SLOTS: Semaphore = Semaphore::const_new(MAX_CONCURRENT_SSE);
static HTTP_REQUESTS_TOTAL: AtomicU64 = AtomicU64::new(0);
static SSE_STREAMS_TOTAL: AtomicU64 = AtomicU64::new(0);

pub(super) fn record_http_request() {
    HTTP_REQUESTS_TOTAL.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route(
            "/v2/submissions/{submission_id}/stream",
            get(submission_stream),
        )
        .route("/metrics", get(prometheus_metrics))
}

struct ChannelBody {
    rx: mpsc::Receiver<Bytes>,
}

impl HttpBody for ChannelBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match Pin::new(&mut self.rx).poll_recv(cx) {
            Poll::Ready(Some(chunk)) => Poll::Ready(Some(Ok(Frame::data(chunk)))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

fn format_sse_status(status: &codenexus_core::runtime::store::Status) -> String {
    let payload = json!({
        "submission_id": status.submission_id,
        "problem_id": status.problem_id,
        "revision": status.revision,
        "state": status.state,
        "result": status.result,
        "score_basis_points": status.score_basis_points,
    });
    format!("event: status\ndata: {payload}\n\n")
}

async fn submission_stream(
    State(state): State<WebState>,
    Path(submission_id): Path<String>,
    request: Request,
) -> Result<Response, StatusCode> {
    if submission_id.is_empty()
        || submission_id.len() > 128
        || submission_id.contains('\0')
        || request.uri().query().is_some()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let permit = SSE_SLOTS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    // Validate ownership & get initial state synchronously so 401/404 are returned as real HTTP codes.
    let first_tok = token.clone();
    let first_id = submission_id.clone();
    let initial = state
        .browser
        .dispatch(move |store| {
            let mut batch = store.status_batch(&[(&first_tok, &first_id)])?;
            Ok(batch.pop().unwrap_or(PollOutcome::NotFound))
        })
        .await?;

    let initial_status = match initial {
        PollOutcome::Found(status) => status,
        PollOutcome::Unauthorized => return Err(StatusCode::UNAUTHORIZED),
        PollOutcome::NotFound => return Err(StatusCode::NOT_FOUND),
    };

    SSE_STREAMS_TOTAL.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel::<Bytes>(8);
    let browser_svc = state.browser.clone();

    tokio::spawn(async move {
        let _permit = permit;
        let first_frame = format_sse_status(&initial_status);
        let mut last_frame = first_frame.clone();
        if tx.send(Bytes::from(first_frame)).await.is_err() {
            return;
        }
        if initial_status.state == "finished" || initial_status.state == "submitted" {
            let _ = tx
                .send(Bytes::from_static(b"event: done\ndata: {}\n\n"))
                .await;
            return;
        }

        let started = Instant::now();
        let mut last_emit = Instant::now();
        let mut interval_ms = 250u64;

        while started.elapsed() < SSE_MAX_DURATION {
            tokio::time::sleep(Duration::from_millis(interval_ms)).await;
            if tx.is_closed() {
                return;
            }
            let tok = token.clone();
            let sid = submission_id.clone();
            let outcome = match browser_svc
                .dispatch(move |store| {
                    let mut batch = store.status_batch(&[(&tok, &sid)])?;
                    Ok(batch.pop().unwrap_or(PollOutcome::NotFound))
                })
                .await
            {
                Ok(PollOutcome::Found(status)) => status,
                _ => break,
            };
            let frame = format_sse_status(&outcome);
            let finished = outcome.state == "finished" || outcome.state == "submitted";
            if frame != last_frame || finished {
                last_frame = frame.clone();
                last_emit = Instant::now();
                if tx.send(Bytes::from(frame)).await.is_err() {
                    return;
                }
                if finished {
                    let _ = tx
                        .send(Bytes::from_static(b"event: done\ndata: {}\n\n"))
                        .await;
                    return;
                }
            } else if last_emit.elapsed() >= SSE_HEARTBEAT_INTERVAL {
                last_emit = Instant::now();
                if tx
                    .send(Bytes::from_static(b": keep-alive\n\n"))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            interval_ms = ((interval_ms as f64) * 1.25).round().min(1500.0) as u64;
        }
        let _ = tx
            .send(Bytes::from_static(b"event: done\ndata: {}\n\n"))
            .await;
    });

    let mut resp = Response::new(Body::new(ChannelBody { rx }));
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-transform"),
    );
    headers.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(resp)
}

const USER_SSE_MAX_DURATION: Duration = Duration::from_secs(300);

pub(super) fn user_events() -> Router<FeatureState> {
    Router::new().route("/v2/events/stream", get(user_events_stream))
}

async fn user_events_stream(
    State(state): State<FeatureState>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = browser::authenticated_token(request.headers(), &state.origin, request.method())?
        .to_owned();
    let permit = SSE_SLOTS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    let first_tok = token.clone();
    let initial = state
        .browser
        .dispatch_authenticated(&first_tok, |store, actor| store.user_event_snapshot(actor))
        .await?;

    SSE_STREAMS_TOTAL.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel::<Bytes>(8);
    let browser_svc = state.browser.clone();

    tokio::spawn(async move {
        let _permit = permit;
        let Ok(first_json) = serde_json::to_string(&initial) else {
            return;
        };
        if tx
            .send(Bytes::from(format!("event: sync\ndata: {first_json}\n\n")))
            .await
            .is_err()
        {
            return;
        }
        let mut last = initial;
        let started = Instant::now();
        let mut last_emit = Instant::now();

        while started.elapsed() < USER_SSE_MAX_DURATION {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if tx.is_closed() {
                return;
            }
            let tok = token.clone();
            let current = match browser_svc
                .dispatch_authenticated(&tok, |store, actor| store.user_event_snapshot(actor))
                .await
            {
                Ok(snap) => snap,
                Err(_) => break,
            };
            if current != last {
                last = current;
                last_emit = Instant::now();
                if let Ok(payload) = serde_json::to_string(&last) {
                    if tx
                        .send(Bytes::from(format!("event: sync\ndata: {payload}\n\n")))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            } else if last_emit.elapsed() >= SSE_HEARTBEAT_INTERVAL {
                last_emit = Instant::now();
                if tx
                    .send(Bytes::from_static(b": keep-alive\n\n"))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        }
    });

    let mut resp = Response::new(Body::new(ChannelBody { rx }));
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-transform"),
    );
    headers.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(resp)
}

async fn prometheus_metrics(
    State(state): State<WebState>,
    ConnectInfo(PeerAddr(peer)): ConnectInfo<PeerAddr>,
    request: Request,
) -> Result<Response, StatusCode> {
    // Allow local scrapers on loopback directly; external scrapers must hold site-operator credentials.
    if !peer.ip().to_canonical().is_loopback() {
        let token =
            browser::authenticated_token(request.headers(), &state.origin, request.method())?
                .to_owned();
        let allowed = state
            .browser
            .dispatch_authenticated(&token, |store, actor| {
                Ok(store
                    .operational_health(actor, codenexus_core::runtime::store::OperationScope::Site)
                    .is_ok())
            })
            .await?;
        if !allowed {
            return Err(StatusCode::FORBIDDEN);
        }
    }

    let snap = state
        .browser
        .dispatch(|store| store.prometheus_snapshot())
        .await?;
    let total_reqs = HTTP_REQUESTS_TOTAL.load(Ordering::Relaxed);
    let total_sse = SSE_STREAMS_TOTAL.load(Ordering::Relaxed);
    let active_sse = MAX_CONCURRENT_SSE.saturating_sub(SSE_SLOTS.available_permits());

    let body = format!(
        "# HELP codenexus_web_requests_total Total HTTP requests admitted by codenexus-web\n\
         # TYPE codenexus_web_requests_total counter\n\
         codenexus_web_requests_total {total_reqs}\n\
         # HELP codenexus_sse_streams_total Total SSE submission streams opened\n\
         # TYPE codenexus_sse_streams_total counter\n\
         codenexus_sse_streams_total {total_sse}\n\
         # HELP codenexus_sse_streams_active Currently open SSE submission streams\n\
         # TYPE codenexus_sse_streams_active gauge\n\
         codenexus_sse_streams_active {active_sse}\n\
         # HELP codenexus_queue_python_queued Queued Python judge tasks\n\
         # TYPE codenexus_queue_python_queued gauge\n\
         codenexus_queue_python_queued {}\n\
         # HELP codenexus_queue_python_running Currently leased Python judge tasks\n\
         # TYPE codenexus_queue_python_running gauge\n\
         codenexus_queue_python_running {}\n\
         # HELP codenexus_queue_compiled_queued Queued compiled-language judge tasks (C++/Java/Rust/Go)\n\
         # TYPE codenexus_queue_compiled_queued gauge\n\
         codenexus_queue_compiled_queued {}\n\
         # HELP codenexus_queue_compiled_running Currently leased compiled-language judge tasks\n\
         # TYPE codenexus_queue_compiled_running gauge\n\
         codenexus_queue_compiled_running {}\n\
         # HELP codenexus_finished_last_hour Submissions finished in the last 60 minutes\n\
         # TYPE codenexus_finished_last_hour gauge\n\
         codenexus_finished_last_hour {}\n\
         # HELP codenexus_system_errors_last_hour System errors recorded in the last 60 minutes\n\
         # TYPE codenexus_system_errors_last_hour gauge\n\
         codenexus_system_errors_last_hour {}\n\
         # HELP codenexus_active_sessions Active unexpired browser/API sessions\n\
         # TYPE codenexus_active_sessions gauge\n\
         codenexus_active_sessions {}\n",
        snap.queued_python,
        snap.running_python,
        snap.queued_compiled,
        snap.running_compiled,
        snap.finished_last_hour,
        snap.system_errors_last_hour,
        snap.active_sessions,
    );

    Ok((
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
        )],
        body,
    )
        .into_response())
}
