use std::{
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    body::Body,
    http::{header, uri::Authority, HeaderMap, HeaderName, Request, Response, StatusCode, Uri},
};
use bytes::Bytes;
use http_body::{Body as HttpBody, Frame, SizeHint};
use hyper_util::{
    client::legacy::{connect::HttpConnector, Client},
    rt::{TokioExecutor, TokioTimer},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{empty, legacy_route, LegacyRoute};

#[derive(Clone)]
struct Pool {
    client: Client<HttpConnector, Body>,
    slots: Arc<Semaphore>,
}

impl Pool {
    fn new(capacity: usize) -> Self {
        let mut connector = HttpConnector::new();
        connector.set_connect_timeout(Some(Duration::from_secs(2)));
        connector.set_nodelay(true);
        let client = Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_idle_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(capacity)
            .retry_canceled_requests(false)
            .build(connector);
        Self {
            client,
            slots: Arc::new(Semaphore::new(capacity)),
        }
    }
}

#[derive(Clone)]
pub(super) struct Proxy {
    authority: Authority,
    poll: Pool,
    other: Pool,
}

impl Proxy {
    pub(super) fn new(upstream: SocketAddr, poll: usize, other: usize) -> Self {
        Self {
            authority: upstream
                .to_string()
                .parse()
                .expect("socket address authority"),
            poll: Pool::new(poll),
            other: Pool::new(other),
        }
    }

    pub(super) async fn forward(&self, request: Request<Body>) -> Response<Body> {
        let pool =
            if legacy_route(request.method(), request.uri().path()) == Some(LegacyRoute::Poll) {
                &self.poll
            } else {
                &self.other
            };
        let Ok(slot) = pool.slots.clone().try_acquire_owned() else {
            return empty(StatusCode::SERVICE_UNAVAILABLE);
        };
        let (mut parts, body) = request.into_parts();
        let Some(path) = parts.uri.path_and_query().cloned() else {
            return empty(StatusCode::BAD_REQUEST);
        };
        let Ok(uri) = Uri::builder()
            .scheme("http")
            .authority(self.authority.clone())
            .path_and_query(path)
            .build()
        else {
            return empty(StatusCode::BAD_REQUEST);
        };
        parts.uri = uri;
        parts.version = hyper::Version::HTTP_11;
        strip_hop_headers(&mut parts.headers);
        parts.headers.remove(header::HOST);
        parts.headers.remove(header::COOKIE);
        strip_forwarding_headers(&mut parts.headers);
        let request = Request::from_parts(parts, Body::new(StreamBody { body, _slot: None }));
        let response =
            match tokio::time::timeout(Duration::from_secs(45), pool.client.request(request)).await
            {
                Ok(Ok(response)) => response,
                _ => return empty(StatusCode::SERVICE_UNAVAILABLE),
            };
        let (mut parts, body) = response.into_parts();
        strip_hop_headers(&mut parts.headers);
        let body = Body::new(StreamBody {
            body: Body::new(body),
            _slot: Some(slot),
        });
        Response::from_parts(parts, body)
    }
}

struct StreamBody {
    body: Body,
    _slot: Option<OwnedSemaphorePermit>,
}

impl HttpBody for StreamBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        loop {
            match Pin::new(&mut self.body).poll_frame(cx) {
                Poll::Ready(Some(Ok(frame))) if frame.is_trailers() => continue,
                result => return result,
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

fn strip_hop_headers(headers: &mut HeaderMap) {
    let nominated: Vec<_> = headers
        .get_all(header::CONNECTION)
        .iter()
        .flat_map(|value| value.as_bytes().split(|byte| *byte == b','))
        .filter_map(|name| HeaderName::from_bytes(name.trim_ascii()).ok())
        .collect();
    for name in nominated {
        headers.remove(name);
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

fn strip_forwarding_headers(headers: &mut HeaderMap) {
    let names: Vec<_> = headers
        .keys()
        .filter(|name| {
            name.as_str().starts_with("x-forwarded-")
                || matches!(
                    name.as_str(),
                    "forwarded" | "x-real-ip" | super::CLIENT_IP_HEADER
                )
        })
        .cloned()
        .collect();
    for name in names {
        headers.remove(name);
    }
}
