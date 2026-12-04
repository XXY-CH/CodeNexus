//! Same-origin browser and compatibility HTTP gateway.
use std::{
    env,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use codenexus_core::runtime::Result;
use tokio::net::TcpListener;
use tower_http::services::ServeDir;
use url::{Host, Url};

#[path = "shared/admission.rs"]
mod admission;
#[path = "web/analysis.rs"]
mod analysis;
#[path = "web/api_errors.rs"]
mod api_errors;
#[path = "web/authoring.rs"]
mod authoring;
#[path = "web/browser.rs"]
mod browser;
#[path = "web/contests.rs"]
mod contests;
#[path = "web/homework.rs"]
mod homework;
#[path = "web/legacy.rs"]
mod legacy;
#[path = "web/operations.rs"]
mod operations;
#[path = "web/personal.rs"]
mod personal;
#[path = "web/problem_similarity.rs"]
mod problem_similarity;
#[path = "web/proxy.rs"]
mod proxy;
#[path = "web/rankings.rs"]
mod rankings;
#[path = "web/rosters.rs"]
mod rosters;
#[path = "web/teaching.rs"]
mod teaching;

use admission::{Admission, IpAdmission};
use browser::BrowserService;
use proxy::{Proxy, SampleProxy};

const CLIENT_IP_HEADER: &str = "x-codenexus-client-ip";

#[derive(Clone)]
struct WebState {
    browser: BrowserService,
    analysis: analysis::Model,
    proxy: Proxy,
    samples: Option<SampleProxy>,
    origin: HeaderValue,
    static_files: ServeDir,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LegacyRoute {
    Poll,
    Credentials,
    Other,
}

fn legacy_route(method: &Method, path: &str) -> Option<LegacyRoute> {
    match (method, path) {
        (&Method::POST, "/v2/students" | "/v2/sessions") => Some(LegacyRoute::Credentials),
        (&Method::POST, "/v2/practice/submissions") => Some(LegacyRoute::Other),
        (
            &Method::GET,
            "/healthz"
            | "/v2/judge/languages"
            | "/v2/me/profile"
            | "/v2/me/submissions"
            | "/v2/problems",
        ) => Some(LegacyRoute::Other),
        (&Method::GET, _) => {
            let segment = |value: &str| !value.is_empty() && !value.contains('/');
            if path.strip_prefix("/v2/problems/").is_some_and(segment) {
                return Some(LegacyRoute::Other);
            }
            let (id, suffix) = path.strip_prefix("/v2/submissions/")?.split_once('/')?;
            if !segment(id) {
                return None;
            }
            match suffix {
                "status" => Some(LegacyRoute::Poll),
                "details" => Some(LegacyRoute::Other),
                _ => None,
            }
        }
        _ => None,
    }
}

fn empty(status: StatusCode) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
    )
        .into_response()
}

fn same_origin(headers: &HeaderMap, trusted: &HeaderValue) -> bool {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    origins.next() == Some(trusted) && origins.next().is_none()
}

async fn sample_request(State(state): State<WebState>, request: Request) -> Response {
    let Some(samples) = state.samples else {
        return empty(StatusCode::NOT_FOUND);
    };
    if request.uri().query().is_some() {
        return empty(StatusCode::BAD_REQUEST);
    }
    let token =
        match browser::authenticated_token(request.headers(), &state.origin, request.method()) {
            Ok(token) => token.to_owned(),
            Err(status) => return empty(status),
        };
    samples.forward(request, &token).await
}

async fn legacy_or_static(State(mut state): State<WebState>, mut request: Request) -> Response {
    let path = request.uri().path();
    if legacy_route(request.method(), path).is_some() {
        if !request.headers().contains_key(header::AUTHORIZATION) {
            if let Some(token) = browser::session_token(request.headers()) {
                if request.method() != Method::GET && !same_origin(request.headers(), &state.origin)
                {
                    return empty(StatusCode::FORBIDDEN);
                }
                let mut authorization = HeaderValue::from_str(&format!("Bearer {token}"))
                    .expect("validated session token");
                authorization.set_sensitive(true);
                request
                    .headers_mut()
                    .insert(header::AUTHORIZATION, authorization);
            }
        }
        return state.proxy.forward(request).await;
    }
    if path == "/healthz" || path == "/v2" || path.starts_with("/v2/") {
        return empty(StatusCode::NOT_FOUND);
    }
    // The prototype uses hash navigation and relative asset URLs.
    let page = request.method() == Method::GET
        && path
            .strip_prefix('/')
            .is_some_and(|path| !path.contains(['.', '/']))
        && request.headers().get(header::ACCEPT).is_some_and(|value| {
            value.to_str().is_ok_and(|value| {
                value
                    .split(',')
                    .any(|item| item.trim().split(';').next() == Some("text/html"))
            })
        });
    let Ok(response) = state.static_files.try_call(request).await else {
        return empty(StatusCode::INTERNAL_SERVER_ERROR);
    };
    if page && response.status() == StatusCode::NOT_FOUND {
        let Ok(response) = state
            .static_files
            .try_call(Request::new(Body::empty()))
            .await
        else {
            return empty(StatusCode::INTERNAL_SERVER_ERROR);
        };
        return response.map(Body::new);
    }
    response.map(Body::new)
}

struct Limits {
    trusted_proxy: Option<IpAddr>,
    credentials: IpAdmission,
    poll: IpAdmission,
    other: IpAdmission,
}

impl Limits {
    fn client_ip(&self, headers: &HeaderMap, peer: IpAddr) -> Option<IpAddr> {
        let peer = peer.to_canonical();
        if self.trusted_proxy != Some(peer) {
            return Some(peer);
        }
        let mut values = headers.get_all(CLIENT_IP_HEADER).iter();
        let ip = values.next()?.to_str().ok()?.parse::<IpAddr>().ok()?;
        values.next().is_none().then_some(ip.to_canonical())
    }
}

async fn admit(
    State(limits): State<Arc<Limits>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let Some(ip) = limits.client_ip(request.headers(), peer.ip()) else {
        return empty(StatusCode::BAD_REQUEST);
    };
    let limit = match legacy_route(request.method(), request.uri().path()) {
        Some(LegacyRoute::Poll) => &limits.poll,
        Some(LegacyRoute::Credentials) => &limits.credentials,
        _ if request.method() == Method::POST
            && matches!(
                request.uri().path(),
                "/v2/browser/students" | "/v2/browser/session"
            ) =>
        {
            &limits.credentials
        }
        _ => &limits.other,
    };
    match limit.admit(ip) {
        Admission::Allowed => next.run(request).await,
        Admission::RateLimited(seconds) => {
            let mut response = empty(StatusCode::TOO_MANY_REQUESTS);
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
            response
        }
        Admission::AtCapacity => empty(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn optional_setting(name: &str) -> Result<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn setting(name: &str, default: usize, max: usize) -> Result<usize> {
    let value = optional_setting(name)?
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(default);
    if !(1..=max).contains(&value) {
        return Err(format!("{name} must be between 1 and {max}").into());
    }
    Ok(value)
}

fn origin(value: &str) -> Result<HeaderValue> {
    let url = Url::parse(value)?;
    let loopback = match url.host() {
        Some(Host::Domain(host)) => host == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || url.origin().ascii_serialization() != value
    {
        return Err(
            "CODENEXUS_WEB_ORIGIN must be an exact HTTPS origin or a loopback HTTP origin".into(),
        );
    }
    Ok(HeaderValue::from_str(value)?)
}

fn socket(name: &str, default: &str) -> Result<SocketAddr> {
    Ok(optional_setting(name)?
        .as_deref()
        .unwrap_or(default)
        .parse()?)
}

fn static_files(path: &Path) -> Result<ServeDir> {
    if !path.join("index.html").metadata()?.is_file() {
        return Err("CODENEXUS_WEB_STATIC_DIR must contain index.html".into());
    }
    Ok(ServeDir::new(path))
}

fn sample_proxy() -> Result<Option<SampleProxy>> {
    let Some(upstream) = optional_setting("CODENEXUS_WEB_SAMPLES_UPSTREAM")? else {
        return Ok(None);
    };
    let upstream: SocketAddr = upstream.parse()?;
    if !upstream.ip().is_loopback() || upstream.port() == 0 {
        return Err("CODENEXUS_WEB_SAMPLES_UPSTREAM must be a loopback socket address".into());
    }
    let token = env::var("CODENEXUS_SAMPLES_TOKEN")?;
    if !(32..=256).contains(&token.len()) || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(
            "CODENEXUS_SAMPLES_TOKEN must contain 32 to 256 visible ASCII characters".into(),
        );
    }
    Ok(Some(SampleProxy::new(
        upstream,
        &token,
        setting("CODENEXUS_WEB_SAMPLES_UPSTREAM_LIMIT", 32, 1024)?,
    )?))
}

#[tokio::main]
async fn main() -> Result<()> {
    let bind = socket("CODENEXUS_WEB_BIND", "127.0.0.1:8080")?;
    let upstream = socket("CODENEXUS_WEB_UPSTREAM", "127.0.0.1:8081")?;
    if !upstream.ip().is_loopback() || upstream.port() == 0 {
        return Err("CODENEXUS_WEB_UPSTREAM must be a loopback socket address".into());
    }
    let origin = origin(&env::var("CODENEXUS_WEB_ORIGIN")?)?;
    let static_dir = PathBuf::from(
        optional_setting("CODENEXUS_WEB_STATIC_DIR")?.unwrap_or_else(|| "prototype".into()),
    );
    let files = static_files(&static_dir)?;
    let peers = setting("CODENEXUS_WEB_RATE_PEERS", 16_384, 100_000)?;
    let limits = Arc::new(Limits {
        trusted_proxy: optional_setting("CODENEXUS_WEB_TRUSTED_PROXY")?
            .map(|value| value.parse::<IpAddr>().map(|ip| ip.to_canonical()))
            .transpose()?,
        credentials: IpAdmission::new(
            setting("CODENEXUS_WEB_AUTH_RATE", 4, 10_000)?,
            setting("CODENEXUS_WEB_AUTH_BURST", 16, 100_000)?,
            peers,
        ),
        poll: IpAdmission::new(
            setting("CODENEXUS_WEB_POLL_RATE", 24_000, 100_000)?,
            setting("CODENEXUS_WEB_POLL_BURST", 32_000, 100_000)?,
            peers,
        ),
        other: IpAdmission::new(
            setting("CODENEXUS_WEB_OTHER_RATE", 128, 100_000)?,
            setting("CODENEXUS_WEB_OTHER_BURST", 256, 100_000)?,
            peers,
        ),
    });
    let proxy = Proxy::new(
        upstream,
        setting("CODENEXUS_WEB_POLL_UPSTREAM", 2048, 100_000)?,
        setting("CODENEXUS_WEB_OTHER_UPSTREAM", 128, 100_000)?,
    );
    let db_url = env::var("CODENEXUS_DATABASE_URL")?;
    let browser = BrowserService::new(
        &db_url,
        setting("CODENEXUS_WEB_STORE_WORKERS", 2, 32)?,
        setting("CODENEXUS_WEB_STORE_QUEUE", 64, 4096)?,
    )?;
    let samples = sample_proxy()?;
    let mut router = personal::router()
        .merge(rankings::router())
        .merge(homework::router())
        .merge(problem_similarity::router())
        .merge(authoring::router())
        .merge(rosters::router())
        .merge(teaching::router())
        .merge(contests::router())
        .merge(legacy::router())
        .merge(analysis::router())
        .merge(operations::router());
    if samples.is_some() {
        router = router.merge(
            Router::new()
                .route("/v2/sample-runs", post(sample_request))
                .route("/v2/sample-runs/{job_id}", get(sample_request))
                .route_layer(middleware::from_fn(browser::no_store)),
        );
    }
    let router = router
        .layer(middleware::from_fn(api_errors::format_response))
        .merge(browser::router())
        .fallback(legacy_or_static)
        .layer(middleware::from_fn_with_state(limits, admit))
        .with_state(WebState {
            browser,
            analysis: analysis::Model::from_env(),
            proxy,
            samples,
            origin,
            static_files: files,
        });
    let listener = TcpListener::bind(bind).await?;
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_writes_require_one_exact_origin() {
        let trusted = origin("https://practice.example").unwrap();
        let mut headers = HeaderMap::new();
        assert!(!same_origin(&headers, &trusted));
        headers.append(header::ORIGIN, trusted.clone());
        assert!(same_origin(&headers, &trusted));
        headers.append(header::ORIGIN, trusted.clone());
        assert!(!same_origin(&headers, &trusted));
        assert!(origin("https://practice.example/").is_err());
        assert!(origin("http://practice.example").is_err());
        assert!(origin("http://localhost:8080").is_ok());
    }

    #[test]
    fn only_a_trusted_peer_can_assert_a_single_client_ip() {
        let proxy = IpAddr::from([127, 0, 0, 1]);
        let client = IpAddr::from([192, 0, 2, 1]);
        let claimed = IpAddr::from([198, 51, 100, 1]);
        let limits = Limits {
            trusted_proxy: Some(proxy),
            credentials: IpAdmission::new(1, 1, 1),
            poll: IpAdmission::new(1, 1, 1),
            other: IpAdmission::new(1, 1, 1),
        };
        let mut headers = HeaderMap::new();
        assert_eq!(limits.client_ip(&headers, proxy), None);
        headers.append(CLIENT_IP_HEADER, HeaderValue::from_static("198.51.100.1"));
        assert_eq!(limits.client_ip(&headers, client), Some(client));
        assert_eq!(limits.client_ip(&headers, proxy), Some(claimed));
        headers.append(CLIENT_IP_HEADER, HeaderValue::from_static("192.0.2.1"));
        assert_eq!(limits.client_ip(&headers, proxy), None);
    }
}
