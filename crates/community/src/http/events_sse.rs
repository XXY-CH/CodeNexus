use std::{
    pin::Pin,
    task::{Context, Poll},
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{header, HeaderValue, StatusCode},
    response::Response,
    routing::get,
    Router,
};
use bytes::Bytes;
use codenexus_core::runtime::service::authenticated_token;
use http_body::{Body as HttpBody, Frame};
use tokio::sync::{mpsc, Semaphore};

use super::CommunityState;

const MAX_CONCURRENT_SSE: usize = 256;
const USER_SSE_MAX_DURATION: Duration = Duration::from_secs(300);
const SSE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

static SSE_SLOTS: Semaphore = Semaphore::const_new(MAX_CONCURRENT_SSE);

struct ChannelBody {
    rx: mpsc::Receiver<Bytes>,
}

impl HttpBody for ChannelBody {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(bytes)) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

pub(super) fn router() -> Router<CommunityState> {
    Router::new().route("/v2/events/stream", get(user_events_stream))
}

async fn user_events_stream(
    State(state): State<CommunityState>,
    request: Request,
) -> Result<Response, StatusCode> {
    if request.uri().query().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = authenticated_token(request.headers(), &state.origin, request.method())?.to_owned();
    let permit = SSE_SLOTS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    let first_tok = token.clone();
    let initial = state
        .pool
        .dispatch_authenticated(&first_tok, |store, actor| store.user_event_snapshot(actor))
        .await?;

    let (tx, rx) = mpsc::channel::<Bytes>(8);
    let pool = state.pool.clone();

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
            let current = match pool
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
