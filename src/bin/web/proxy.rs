use std::{
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    body::{to_bytes, Body},
    http::{
        header, uri::Authority, HeaderMap, HeaderName, HeaderValue, Method, Request, Response,
        StatusCode, Uri,
    },
};
use bytes::Bytes;
use http_body::{Body as HttpBody, Frame, SizeHint};
use hyper_util::{
    client::legacy::{connect::HttpConnector, Client},
    rt::{TokioExecutor, TokioTimer},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{empty, legacy_route, LegacyRoute};

const SAMPLE_BODY_LIMIT: usize = 400 * 1024;
const SAMPLE_RESPONSE_LIMIT: usize = 512 * 1024;
const SAMPLE_SESSION_HEADER: &str = "x-codenexus-session";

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
        parts.headers.remove(SAMPLE_SESSION_HEADER);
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

#[derive(Clone)]
pub(super) struct SampleProxy {
    authority: Authority,
    authorization: HeaderValue,
    pool: Pool,
}

impl SampleProxy {
    pub(super) fn new(
        upstream: SocketAddr,
        token: &str,
        capacity: usize,
    ) -> codenexus_core::runtime::Result<Self> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {token}"))?;
        authorization.set_sensitive(true);
        Ok(Self {
            authority: upstream
                .to_string()
                .parse()
                .expect("socket address authority"),
            authorization,
            pool: Pool::new(capacity),
        })
    }

    pub(super) async fn forward(&self, request: Request<Body>, session: &str) -> Response<Body> {
        let mut session = HeaderValue::from_str(session).expect("validated session token");
        session.set_sensitive(true);
        let Ok(_slot) = self.pool.slots.try_acquire() else {
            return empty(StatusCode::SERVICE_UNAVAILABLE);
        };
        let (parts, body) = request.into_parts();
        let Ok(uri) = Uri::builder()
            .scheme("http")
            .authority(self.authority.clone())
            .path_and_query(parts.uri.path())
            .build()
        else {
            return empty(StatusCode::BAD_REQUEST);
        };
        let mut request = Request::builder()
            .method(parts.method.clone())
            .uri(uri)
            .header(header::AUTHORIZATION, self.authorization.clone())
            .header(SAMPLE_SESSION_HEADER, session);
        let body = if parts.method == Method::POST {
            if let Some(content_type) = parts.headers.get(header::CONTENT_TYPE) {
                request = request.header(header::CONTENT_TYPE, content_type);
            }
            match tokio::time::timeout(Duration::from_secs(5), to_bytes(body, SAMPLE_BODY_LIMIT))
                .await
            {
                Ok(Ok(bytes)) => Body::from(bytes),
                Ok(Err(error))
                    if std::error::Error::source(&error)
                        .is_some_and(|source| source.is::<http_body_util::LengthLimitError>()) =>
                {
                    return empty(StatusCode::PAYLOAD_TOO_LARGE);
                }
                Ok(Err(_)) => return empty(StatusCode::BAD_REQUEST),
                Err(_) => return empty(StatusCode::REQUEST_TIMEOUT),
            }
        } else {
            Body::empty()
        };
        let request = request.body(body).expect("validated sample request");
        let result = tokio::time::timeout(Duration::from_secs(40), async {
            let response = self.pool.client.request(request).await.ok()?;
            let (parts, body) = response.into_parts();
            let body = to_bytes(Body::new(body), SAMPLE_RESPONSE_LIMIT)
                .await
                .ok()?;
            let mut response = empty(parts.status);
            for name in [header::CONTENT_TYPE, header::RETRY_AFTER] {
                if let Some(value) = parts.headers.get(&name) {
                    response.headers_mut().insert(name, value.clone());
                }
            }
            response.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            *response.body_mut() = Body::from(body);
            Some(response)
        })
        .await;
        match result {
            Ok(Some(response)) => response,
            _ => empty(StatusCode::SERVICE_UNAVAILABLE),
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn sample_proxy_rebuilds_headers_and_bounds_uploads() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = SampleProxy::new(listener.local_addr().unwrap(), "service-token", 1).unwrap();
        let upstream = post(|request: Request<Body>| async move {
            let headers = request.headers();
            assert_eq!(headers[header::AUTHORIZATION], "Bearer service-token");
            assert_eq!(headers[SAMPLE_SESSION_HEADER], "student-token");
            assert_eq!(headers[header::CONTENT_TYPE], "application/json");
            for name in ["cookie", "origin", "x-forwarded-for", "x-client-secret"] {
                assert!(!headers.contains_key(name), "{name}");
            }
            assert_eq!(to_bytes(request.into_body(), 2).await.unwrap(), "{}");
            Response::builder()
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::SET_COOKIE, "upstream=secret")
                .header(SAMPLE_SESSION_HEADER, "student-token")
                .body(Body::from("{}"))
                .unwrap()
        });
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/v2/sample-runs", upstream))
                .await
                .unwrap();
        });
        let request = |body: Body| {
            Request::post("/v2/sample-runs")
                .header(header::AUTHORIZATION, "Bearer client-token")
                .header(header::COOKIE, "some=secret")
                .header(header::ORIGIN, "https://example.test")
                .header("x-forwarded-for", "192.0.2.1")
                .header("x-client-secret", "must-not-forward")
                .header(SAMPLE_SESSION_HEADER, "forged-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(body)
                .unwrap()
        };
        let response = proxy
            .forward(request(Body::from("{}")), "student-token")
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        assert!(!response.headers().contains_key(SAMPLE_SESSION_HEADER));
        assert_eq!(to_bytes(response.into_body(), 2).await.unwrap(), "{}");

        let response = proxy
            .forward(
                request(Body::from(vec![b'x'; SAMPLE_BODY_LIMIT + 1])),
                "student-token",
            )
            .await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        server.abort();
    }
}
