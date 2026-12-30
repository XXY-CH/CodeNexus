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
        header,
        uri::{Authority, Scheme},
        HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode, Uri,
    },
};
use bytes::Bytes;
use codenexus_contracts::PRINCIPAL_HEADER;
use codenexus_core::runtime::service::encode_principal_header;
use http_body::{Body as HttpBody, Frame, SizeHint};
use hyper_util::{
    client::legacy::{connect::HttpConnector, Client},
    rt::{TokioExecutor, TokioTimer},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{empty, ClientIp, LegacyRoute};

const SAMPLE_BODY_LIMIT: usize = 400 * 1024;
const SAMPLE_RESPONSE_LIMIT: usize = 512 * 1024;
// Cap concurrent HTTP/1.1 requests independently of the admitted burst.
const POLL_CONNECTION_LIMIT: usize = 64;
const POLL_SLOT_WAIT: Duration = Duration::from_secs(2);
const SAMPLE_SESSION_HEADER: &str = "x-codenexus-session";
const INTERNAL_AUTH_HEADER: &str = "x-codenexus-internal-auth";
const INTERNAL_CLIENT_IP_HEADER: &str = "x-codenexus-internal-client-ip";

const INTERNAL_AUTH_HEADER_NAME: HeaderName = HeaderName::from_static(INTERNAL_AUTH_HEADER);
const SAMPLE_SESSION_HEADER_NAME: HeaderName = HeaderName::from_static(SAMPLE_SESSION_HEADER);
const HOP_HEADERS: [HeaderName; 10] = [
    header::CONNECTION,
    HeaderName::from_static("keep-alive"),
    header::PROXY_AUTHENTICATE,
    header::PROXY_AUTHORIZATION,
    HeaderName::from_static("proxy-connection"),
    header::TE,
    header::TRAILER,
    header::TRANSFER_ENCODING,
    header::UPGRADE,
    HeaderName::from_static("http2-settings"),
];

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
        connector.set_keepalive(Some(Duration::from_secs(30)));
        let client = Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_idle_timeout(Duration::from_secs(60))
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
    internal_auth: Option<HeaderValue>,
    poll: Pool,
    poll_waiters: Arc<Semaphore>,
    other: Pool,
}

impl Proxy {
    pub(super) fn new(
        upstream: SocketAddr,
        poll: usize,
        other: usize,
        internal_auth: Option<&str>,
    ) -> codenexus_core::runtime::Result<Self> {
        let internal_auth = internal_auth
            .map(|token| {
                let mut value = HeaderValue::from_str(token)?;
                value.set_sensitive(true);
                Ok::<_, axum::http::header::InvalidHeaderValue>(value)
            })
            .transpose()?;
        let poll_connections = poll.min(POLL_CONNECTION_LIMIT);
        Ok(Self {
            authority: upstream
                .to_string()
                .parse()
                .expect("socket address authority"),
            internal_auth,
            poll: Pool::new(poll_connections),
            poll_waiters: Arc::new(Semaphore::new(poll - poll_connections)),
            other: Pool::new(other),
        })
    }

    pub(super) async fn forward(
        &self,
        request: Request<Body>,
        route: LegacyRoute,
    ) -> Response<Body> {
        let pool = if route == LegacyRoute::Poll {
            &self.poll
        } else {
            &self.other
        };
        let slot = match Arc::clone(&pool.slots).try_acquire_owned() {
            Ok(slot) => slot,
            Err(_) if route == LegacyRoute::Poll => {
                let Ok(_waiter) = self.poll_waiters.try_acquire() else {
                    return empty(StatusCode::SERVICE_UNAVAILABLE);
                };
                let Ok(Ok(slot)) =
                    tokio::time::timeout(POLL_SLOT_WAIT, Arc::clone(&pool.slots).acquire_owned())
                        .await
                else {
                    return empty(StatusCode::SERVICE_UNAVAILABLE);
                };
                slot
            }
            Err(_) => return empty(StatusCode::SERVICE_UNAVAILABLE),
        };
        let (mut parts, body) = request.into_parts();
        let mut uri_parts = parts.uri.into_parts();
        if uri_parts.path_and_query.is_none() {
            return empty(StatusCode::BAD_REQUEST);
        }
        uri_parts.scheme = Some(Scheme::HTTP);
        uri_parts.authority = Some(self.authority.clone());
        let Ok(uri) = Uri::from_parts(uri_parts) else {
            return empty(StatusCode::BAD_REQUEST);
        };
        parts.uri = uri;
        parts.version = hyper::Version::HTTP_11;
        strip_hop_headers(&mut parts.headers, true);
        parts.headers.remove(header::HOST);
        parts.headers.remove(header::COOKIE);
        parts.headers.remove(&SAMPLE_SESSION_HEADER_NAME);
        parts.headers.remove(&INTERNAL_AUTH_HEADER_NAME);
        strip_forwarding_headers(&mut parts.headers);
        if let Some(auth) = &self.internal_auth {
            parts
                .headers
                .insert(INTERNAL_AUTH_HEADER_NAME.clone(), auth.clone());
            if route == LegacyRoute::Credentials {
                let Some(&ClientIp(ip)) = parts.extensions.get() else {
                    return empty(StatusCode::INTERNAL_SERVER_ERROR);
                };
                let client_ip = HeaderValue::from_str(&ip.to_string()).expect("validated IP");
                parts.headers.insert(INTERNAL_CLIENT_IP_HEADER, client_ip);
            }
        }
        let forward_body = if parts.method == Method::GET
            || parts.method == Method::HEAD
            || body.is_end_stream()
        {
            Body::empty()
        } else {
            Body::new(StreamBody { body, _slot: None })
        };
        let request = Request::from_parts(parts, forward_body);
        let response =
            match tokio::time::timeout(Duration::from_secs(45), pool.client.request(request)).await
            {
                Ok(Ok(response)) => response,
                _ => return empty(StatusCode::SERVICE_UNAVAILABLE),
            };
        let (mut parts, body) = response.into_parts();
        strip_hop_headers(&mut parts.headers, false);
        parts.headers.remove(header::SET_COOKIE);
        parts.headers.remove(&INTERNAL_AUTH_HEADER_NAME);
        parts.headers.remove(INTERNAL_CLIENT_IP_HEADER);
        let body = if body.is_end_stream() {
            drop(slot);
            Body::empty()
        } else {
            Body::new(StreamBody {
                body,
                _slot: Some(slot),
            })
        };
        Response::from_parts(parts, body)
    }
}

#[derive(Clone)]
pub(super) struct FeatureProxy {
    authority: Authority,
    token: HeaderValue,
    feature: super::feature_service::Feature,
    origin: HeaderValue,
    browser: super::browser::BrowserService,
    requests: Pool,
    streams: Pool,
}

impl FeatureProxy {
    pub(super) fn new(
        feature: super::feature_service::Feature,
        upstream: SocketAddr,
        token: HeaderValue,
        origin: HeaderValue,
        browser: super::browser::BrowserService,
    ) -> Self {
        Self {
            authority: upstream
                .to_string()
                .parse()
                .expect("socket address authority"),
            feature,
            token,
            origin,
            browser,
            requests: Pool::new(64),
            streams: Pool::new(512),
        }
    }

    pub(super) async fn forward(
        &self,
        request: Request<Body>,
    ) -> Result<Response<Body>, StatusCode> {
        let (parts, body) = request.into_parts();
        let pool = if parts.uri.path() == "/v2/events/stream" {
            &self.streams
        } else {
            &self.requests
        };
        let slot = pool
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let uri = Uri::builder()
            .scheme(Scheme::HTTP)
            .authority(self.authority.clone())
            .path_and_query(
                parts
                    .uri
                    .path_and_query()
                    .ok_or(StatusCode::BAD_REQUEST)?
                    .clone(),
            )
            .build()
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        let mut outgoing = Request::builder()
            .method(parts.method.clone())
            .uri(uri)
            .header(self.feature.token_header(), self.token.clone());
        // Validate cookie Origin and resolve authenticated Principal against Core DB
        // here so downstream domain services never query Core's sessions/api_keys tables.
        match super::browser::authenticated_token(&parts.headers, &self.origin, &parts.method) {
            Ok(session) => {
                let mut value = HeaderValue::from_str(&format!("Bearer {session}"))
                    .map_err(|_| StatusCode::UNAUTHORIZED)?;
                value.set_sensitive(true);
                outgoing = outgoing.header(header::AUTHORIZATION, value);
                if let Ok(Some(principal)) = self.browser.resolve_principal(session).await {
                    if let Some(encoded) = encode_principal_header(&principal) {
                        outgoing = outgoing.header(PRINCIPAL_HEADER, encoded);
                    }
                }
            }
            Err(_) if matches!(parts.method, Method::GET | Method::HEAD) => {}
            Err(status) => return Err(status),
        }
        if let Some(value) = parts.headers.get(header::CONTENT_TYPE) {
            outgoing = outgoing.header(header::CONTENT_TYPE, value);
        }
        let bytes = tokio::time::timeout(
            Duration::from_secs(5),
            to_bytes(body, self.feature.body_limit()),
        )
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        let outgoing = outgoing
            .body(Body::from(bytes))
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        let upstream = tokio::time::timeout(Duration::from_secs(10), pool.client.request(outgoing))
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let (mut parts, body) = upstream.into_parts();
        // The service formats application errors. A missing request ID indicates
        // an internal authentication failure or an incompatible endpoint.
        if !parts.headers.contains_key("x-request-id") {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        strip_hop_headers(&mut parts.headers, false);
        parts.headers.remove(header::SET_COOKIE);
        parts.headers.remove(self.feature.token_header());
        Ok(Response::from_parts(
            parts,
            Body::new(StreamBody {
                body,
                _slot: Some(slot),
            }),
        ))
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
        let budget = if parts.method == Method::POST {
            Duration::from_secs(80)
        } else {
            Duration::from_secs(40)
        };
        let result = tokio::time::timeout(budget, async {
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

struct StreamBody<B> {
    body: B,
    _slot: Option<OwnedSemaphorePermit>,
}

impl<B> HttpBody for StreamBody<B>
where
    B: HttpBody<Data = Bytes> + Unpin,
{
    type Data = Bytes;
    type Error = B::Error;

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

fn strip_hop_headers(headers: &mut HeaderMap, is_request: bool) {
    if headers.contains_key(header::CONNECTION) {
        let nominated: Vec<_> = headers
            .get_all(header::CONNECTION)
            .iter()
            .flat_map(|value| value.as_bytes().split(|byte| *byte == b','))
            .filter_map(|name| HeaderName::from_bytes(name.trim_ascii()).ok())
            .filter(|name| {
                // Prevent clients from smuggling away gateway-managed or framing headers via `Connection:`.
                !is_request
                    || !matches!(
                        *name,
                        header::AUTHORIZATION | header::CONTENT_TYPE | header::CONTENT_LENGTH
                    ) && *name != INTERNAL_AUTH_HEADER_NAME
            })
            .collect();
        for name in nominated {
            headers.remove(name);
        }
    }
    let had_transfer_encoding = headers.contains_key(header::TRANSFER_ENCODING);
    for name in &HOP_HEADERS {
        headers.remove(name);
    }
    if is_request && had_transfer_encoding {
        headers.remove(header::CONTENT_LENGTH);
    }
}

fn is_forwarding_header(name: &HeaderName) -> bool {
    let raw = name.as_str();
    raw.starts_with("x-forwarded-")
        || matches!(
            raw,
            "forwarded"
                | "x-real-ip"
                | "true-client-ip"
                | "cf-connecting-ip"
                | "x-cluster-client-ip"
                | "x-original-url"
                | "x-rewrite-url"
                | INTERNAL_CLIENT_IP_HEADER
                | super::CLIENT_IP_HEADER
        )
}

fn strip_forwarding_headers(headers: &mut HeaderMap) {
    if !headers.keys().any(is_forwarding_header) {
        return;
    }
    let names: Vec<_> = headers
        .keys()
        .filter(|name| is_forwarding_header(name))
        .cloned()
        .collect();
    for name in names {
        headers.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use std::future::{poll_fn, Future};

    use axum::{
        routing::{get, post},
        Router,
    };
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn poll_waits_for_upstream_capacity_with_a_bounded_queue() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = Proxy::new(
            listener.local_addr().unwrap(),
            POLL_CONNECTION_LIMIT + 1,
            1,
            None,
        )
        .unwrap();
        let busy = proxy
            .poll
            .slots
            .try_acquire_many(POLL_CONNECTION_LIMIT as u32)
            .unwrap();
        let _other_busy = proxy.other.slots.try_acquire().unwrap();
        let path = "/v2/submissions/example/status";
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    path,
                    get(|headers: HeaderMap| async move {
                        assert_eq!(headers[header::AUTHORIZATION], "Bearer poll-fixture");
                        "{}"
                    }),
                ),
            )
            .await
            .unwrap();
        });
        let request = || {
            Request::get(path)
                .header(header::AUTHORIZATION, "Bearer poll-fixture")
                .body(Body::empty())
                .unwrap()
        };
        let mut waiting = std::pin::pin!(proxy.forward(request(), LegacyRoute::Poll));
        assert!(poll_fn(|cx| Poll::Ready(waiting.as_mut().poll(cx)))
            .await
            .is_pending());
        assert_eq!(
            proxy.forward(request(), LegacyRoute::Poll).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            proxy.forward(request(), LegacyRoute::Other).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        drop(busy);
        let response = waiting.await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(to_bytes(response.into_body(), 2).await.unwrap(), "{}");
        assert_eq!(proxy.poll_waiters.available_permits(), 1);
        server.abort();
    }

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

    #[tokio::test]
    async fn proxy_blocks_header_smuggling_and_injects_internal_auth() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = Proxy::new(
            listener.local_addr().unwrap(),
            2,
            2,
            Some("internal-shared-secret-token-0123456789"),
        )
        .unwrap();
        let upstream = post(|request: Request<Body>| async move {
            let headers = request.headers();
            assert_eq!(headers[header::AUTHORIZATION], "Bearer valid-session");
            assert_eq!(
                headers[INTERNAL_AUTH_HEADER],
                "internal-shared-secret-token-0123456789"
            );
            assert_eq!(headers[INTERNAL_CLIENT_IP_HEADER], "192.0.2.1");
            for forbidden in [
                "cookie",
                "x-custom-hop",
                "x-forwarded-for",
                "x-forwarded-host",
                "forwarded",
                "x-real-ip",
                "x-original-url",
                super::super::CLIENT_IP_HEADER,
            ] {
                assert!(!headers.contains_key(forbidden), "{forbidden}");
            }
            Response::builder()
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::SET_COOKIE, "evil=1")
                .header(INTERNAL_AUTH_HEADER, "leaked")
                .header(INTERNAL_CLIENT_IP_HEADER, "192.0.2.1")
                .body(Body::from("{}"))
                .unwrap()
        });
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/v2/sessions", upstream))
                .await
                .unwrap();
        });
        let request = Request::post("/v2/sessions")
            .header(header::AUTHORIZATION, "Bearer valid-session")
            .header(
                header::CONNECTION,
                "authorization, x-custom-hop, x-codenexus-internal-auth, x-codenexus-internal-client-ip",
            )
            .header("x-custom-hop", "must-strip")
            .header(header::COOKIE, "session=strip-me")
            .header("x-forwarded-for", "1.2.3.4")
            .header("x-forwarded-host", "evil.example")
            .header("forwarded", "for=1.2.3.4")
            .header("x-real-ip", "1.2.3.4")
            .header("x-original-url", "/admin")
            .header(super::super::CLIENT_IP_HEADER, "1.2.3.4")
            .header(INTERNAL_AUTH_HEADER, "forged-internal-secret")
            .header(INTERNAL_CLIENT_IP_HEADER, "1.2.3.4")
            .extension(ClientIp("192.0.2.1".parse().unwrap()))
            .body(Body::empty())
            .unwrap();
        let response = proxy.forward(request, LegacyRoute::Credentials).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        assert!(!response.headers().contains_key(INTERNAL_AUTH_HEADER));
        assert!(!response.headers().contains_key(INTERNAL_CLIENT_IP_HEADER));
        server.abort();
    }
}
