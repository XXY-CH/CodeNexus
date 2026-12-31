//! Same-origin browser and compatibility HTTP gateway.
use std::{
    env,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    body::Body,
    extract::{connect_info::Connected, ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    serve::{IncomingStream, Listener},
    Router,
};
use codenexus_analysis::client::Backend as ScanBackend;
use codenexus_contracts::{TrustedPrincipalHeader, PRINCIPAL_HEADER};
use codenexus_core::{
    identity::{ct_eq, Role},
    runtime::{
        admission::{Admission, IpAdmission},
        Result,
    },
};
use codenexus_messaging::SharedCache;
use percent_encoding::percent_decode_str;
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tower_http::services::ServeDir;
use tower_service::Service;
use url::{Host, Url};

mod ai;
mod analysis;
mod api_errors;
mod api_keys;
mod authoring;
mod browser;
mod community;
mod contests;
mod feature_service;
mod homework;
mod intelligence;
mod legacy;
mod operations;
mod personal;
mod practice_experience;
mod problem_similarity;
mod proxy;
mod rankings;
mod realtime;
mod rosters;
mod teaching;
mod tracks;

use browser::BrowserService;
use feature_service::Feature;
use proxy::{Proxy, SampleProxy};

const CLIENT_IP_HEADER: &str = "x-codenexus-client-ip";
const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
const PERMISSIONS_POLICY: HeaderName = HeaderName::from_static("permissions-policy");
const API_CSP: HeaderValue = HeaderValue::from_static(
    "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
);
const APP_CSP: HeaderValue = HeaderValue::from_static(
    "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'",
);
const NOSNIFF: HeaderValue = HeaderValue::from_static("nosniff");
const DENY_FRAME: HeaderValue = HeaderValue::from_static("DENY");
const REFERRER_SAME_ORIGIN: HeaderValue = HeaderValue::from_static("same-origin");
const PERMISSIONS_RESTRICT: HeaderValue =
    HeaderValue::from_static("camera=(), microphone=(), geolocation=()");
const HSTS_HEADER: HeaderValue = HeaderValue::from_static("max-age=31536000; includeSubDomains");

struct GatewayState {
    proxy: Proxy,
    samples: Option<SampleProxy>,
    static_files: ServeDir,
}

#[derive(Clone, Copy, serde::Serialize)]
struct ServiceModes {
    community: &'static str,
    learning: &'static str,
    teaching: &'static str,
    analysis: &'static str,
    ai: &'static str,
    samples: &'static str,
    redis: &'static str,
}

#[derive(Clone)]
struct WebState {
    browser: BrowserService,
    cache: SharedCache,
    analysis: analysis::Model,
    scans: Option<Arc<ScanBackend>>,
    ai: ai::AiProviderConfig,
    services: ServiceModes,
    origin: HeaderValue,
    site_policy: Arc<std::sync::RwLock<codenexus_core::runtime::store::SitePolicy>>,
    gateway: Arc<GatewayState>,
}

impl WebState {
    fn current_site_policy(&self) -> codenexus_core::runtime::store::SitePolicy {
        *self.site_policy.read().unwrap_or_else(|e| e.into_inner())
    }

    fn set_cached_site_policy(&self, policy: codenexus_core::runtime::store::SitePolicy) {
        if let Ok(mut guard) = self.site_policy.write() {
            *guard = policy;
        }
    }
}

async fn enforce_site_policy(
    State(state): State<WebState>,
    request: Request,
    next: Next,
) -> Response {
    let policy = state.current_site_policy();
    let path = request.uri().path();
    let method = request.method();

    if !policy.allow_self_registration
        && method == Method::POST
        && (path == "/v2/browser/students" || path == "/v2/students")
    {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": "registration_disabled",
                "message": "学生自主注册已关闭，请联系教师或管理员导入账号。"
            })),
        )
            .into_response();
    }

    if !policy.guest_public_access && path.starts_with("/v2/") {
        let guest_allowed = matches!(
            path,
            "/v2/healthz"
                | "/v2/browser/bootstrap"
                | "/v2/browser/session"
                | "/v2/browser/students"
                | "/v2/sessions"
                | "/v2/students"
        );
        if !guest_allowed
            && !request.headers().contains_key(header::AUTHORIZATION)
            && browser::session_token(request.headers()).is_none()
        {
            return (
                StatusCode::UNAUTHORIZED,
                axum::Json(serde_json::json!({
                    "error": "authentication_required",
                    "message": "访客模式仅开放登录门户，请先登录账号。"
                })),
            )
                .into_response();
        }
    }

    next.run(request).await
}

#[derive(Clone, Copy, Debug)]
struct PeerAddr(SocketAddr);

#[derive(Clone, Copy)]
struct ClientIp(IpAddr);

struct NoDelayListener(TcpListener);

impl Connected<IncomingStream<'_, NoDelayListener>> for PeerAddr {
    fn connect_info(stream: IncomingStream<'_, NoDelayListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

impl Listener for NoDelayListener {
    type Io = TcpStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.0.accept().await {
                Ok((stream, addr)) => {
                    let _ = stream.set_nodelay(true);
                    return (stream, addr);
                }
                Err(error) => {
                    if !matches!(
                        error.kind(),
                        std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::Interrupted
                    ) {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.0.local_addr()
    }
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
    if origins.next() != Some(trusted) || origins.next().is_some() {
        return false;
    }
    let mut fetch_sites = headers.get_all(&SEC_FETCH_SITE).iter();
    if let Some(site) = fetch_sites.next() {
        if fetch_sites.next().is_some()
            || !site
                .to_str()
                .is_ok_and(|value| value.eq_ignore_ascii_case("same-origin"))
        {
            return false;
        }
    }
    true
}

fn bearer_header(token: &str) -> HeaderValue {
    debug_assert_eq!(token.len(), 43);
    let mut buf = [0u8; 50];
    buf[..7].copy_from_slice(b"Bearer ");
    buf[7..].copy_from_slice(token.as_bytes());
    let mut value = HeaderValue::from_bytes(&buf).expect("validated session token");
    value.set_sensitive(true);
    value
}

fn valid_static_path(path: &str) -> bool {
    if !path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
        || !personal::valid_escapes(path)
    {
        return false;
    }
    let Ok(decoded) = percent_decode_str(path).decode_utf8() else {
        return false;
    };
    if decoded.contains('\\') || decoded.contains('\0') {
        return false;
    }
    !decoded
        .split('/')
        .any(|segment| segment == ".." || segment.starts_with('.'))
}

async fn sample_request(State(state): State<WebState>, request: Request) -> Response {
    let Some(samples) = state.gateway.samples.as_ref() else {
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

async fn legacy_or_static(State(state): State<WebState>, mut request: Request) -> Response {
    let path = request.uri().path();
    if let Some(route) = legacy_route(request.method(), path) {
        if !request.headers().contains_key(header::AUTHORIZATION) {
            if let Some(token) = browser::session_token(request.headers()) {
                if request.method() != Method::GET && !same_origin(request.headers(), &state.origin)
                {
                    return empty(StatusCode::FORBIDDEN);
                }
                let authorization = bearer_header(token);
                request
                    .headers_mut()
                    .insert(header::AUTHORIZATION, authorization);
            }
        }
        return state.gateway.proxy.forward(request, route).await;
    }
    if path == "/healthz" || path == "/v2" || path.starts_with("/v2/") {
        return empty(StatusCode::NOT_FOUND);
    }
    if !valid_static_path(path) {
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
    // Vite emits content hashes in /assets. Raw development modules revalidate.
    let is_immutable_asset = path.starts_with("/assets/")
        && path.rsplit_once('.').is_some_and(|(stem, _)| {
            stem.rsplit_once('-')
                .is_some_and(|(_, hash)| hash.len() >= 8)
        });
    let mut static_files = state.gateway.static_files.clone();
    // ServeDir's Service implementation maps missing files to 404. In 0.7
    // try_call exposes the underlying I/O error instead.
    let Ok(response) = static_files.call(request).await;
    if page && response.status() == StatusCode::NOT_FOUND {
        let Ok(response) = static_files.call(Request::new(Body::empty())).await;
        let mut response = response.map(Body::new);
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return response;
    }
    let mut response = response.map(Body::new);
    if response.status() == StatusCode::OK {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(if is_immutable_asset {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            }),
        );
    }
    response
}

struct Limits {
    trusted_proxy: Option<IpAddr>,
    https_origin: bool,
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

fn apply_security_headers(response: &mut Response, api_path: bool, https_origin: bool) {
    let headers = response.headers_mut();
    if api_path {
        // Policy and admission responses can return before reaching route middleware.
        headers
            .entry(header::CACHE_CONTROL)
            .or_insert(HeaderValue::from_static("no-store"));
    }
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, NOSNIFF);
    headers.insert(header::X_FRAME_OPTIONS, DENY_FRAME);
    headers.insert(header::REFERRER_POLICY, REFERRER_SAME_ORIGIN);
    headers.insert(PERMISSIONS_POLICY, PERMISSIONS_RESTRICT);
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        if api_path { API_CSP } else { APP_CSP },
    );
    if https_origin {
        headers.insert(header::STRICT_TRANSPORT_SECURITY, HSTS_HEADER);
    }
}

async fn admit(
    State(limits): State<Arc<Limits>>,
    ConnectInfo(PeerAddr(peer)): ConnectInfo<PeerAddr>,
    mut request: Request,
    next: Next,
) -> Response {
    // Strip any client-supplied internal principal header before routing.
    request.headers_mut().remove(PRINCIPAL_HEADER);
    realtime::record_http_request();
    let path = request.uri().path();
    let api_path = path == "/healthz" || path == "/v2" || path.starts_with("/v2/");
    let Some(ip) = limits.client_ip(request.headers(), peer.ip()) else {
        let mut response = empty(StatusCode::BAD_REQUEST);
        apply_security_headers(&mut response, api_path, limits.https_origin);
        return response;
    };
    let limit = match legacy_route(request.method(), path) {
        Some(LegacyRoute::Poll) => &limits.poll,
        Some(LegacyRoute::Credentials) => &limits.credentials,
        _ if request.method() == Method::POST
            && matches!(path, "/v2/browser/students" | "/v2/browser/session") =>
        {
            &limits.credentials
        }
        _ => &limits.other,
    };
    let mut response = match limit.admit(ip) {
        Admission::Allowed => {
            request.extensions_mut().insert(ClientIp(ip));
            next.run(request).await
        }
        Admission::RateLimited(seconds) => {
            let mut response = empty(StatusCode::TOO_MANY_REQUESTS);
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
            response
        }
        Admission::AtCapacity => empty(StatusCode::SERVICE_UNAVAILABLE),
    };
    apply_security_headers(&mut response, api_path, limits.https_origin);
    response
}

fn optional_setting(name: &str) -> Result<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn bool_setting(name: &str) -> Result<bool> {
    match optional_setting(name)?.as_deref() {
        None | Some("") | Some("0") | Some("false") | Some("FALSE") => Ok(false),
        Some("1") | Some("true") | Some("TRUE") => Ok(true),
        Some(_) => Err(format!("{name} must be 0, 1, false, or true").into()),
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

fn setting_or_zero(name: &str, default: u64, max: u64) -> Result<u64> {
    let value = optional_setting(name)?
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(default);
    if value > max {
        return Err(format!("{name} must be between 0 and {max}").into());
    }
    Ok(value)
}

fn optional_bool_setting(name: &str) -> Result<Option<bool>> {
    match optional_setting(name)? {
        None => Ok(None),
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(Some(true)),
            "0" | "false" | "no" | "off" => Ok(Some(false)),
            _ => Err(format!("{name} must be a boolean (true/false/1/0)").into()),
        },
    }
}

fn is_lan_host(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(domain)) => {
            domain == "localhost" || domain.ends_with(".local") || !domain.contains('.')
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Some(Host::Ipv6(ip)) => {
            ip.is_loopback()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
        None => false,
    }
}

fn origin_with_policy(value: &str, allow_insecure_http: bool) -> Result<(HeaderValue, bool)> {
    let url = Url::parse(value)?;
    let loopback = match url.host() {
        Some(Host::Domain(host)) => host == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    let https = url.scheme() == "https";
    let http_allowed =
        url.scheme() == "http" && (loopback || (allow_insecure_http && is_lan_host(url.host())));
    if !(https || http_allowed) || url.origin().ascii_serialization() != value {
        return Err(
            "CODENEXUS_WEB_ORIGIN must be an exact HTTPS origin or a loopback HTTP origin".into(),
        );
    }
    Ok((HeaderValue::from_str(value)?, https))
}

#[cfg(test)]
fn origin(value: &str) -> Result<HeaderValue> {
    origin_with_policy(value, false).map(|(header, _)| header)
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

fn validate_secret_token(name: &str, token: &str) -> Result<()> {
    if !(32..=256).contains(&token.len()) || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(format!("{name} must contain 32 to 256 visible ASCII characters").into());
    }
    Ok(())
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
    validate_secret_token("CODENEXUS_SAMPLES_TOKEN", &token)?;
    Ok(Some(SampleProxy::new(
        upstream,
        &token,
        setting("CODENEXUS_WEB_SAMPLES_UPSTREAM_LIMIT", 32, 1024)?,
    )?))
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

    let allow_insecure_cookie = bool_setting("CODENEXUS_ALLOW_INSECURE_COOKIE")?;
    let (origin, https_origin) =
        origin_with_policy(&env::var("CODENEXUS_WEB_ORIGIN")?, allow_insecure_cookie)?;
    browser::configure_cookie_mode(allow_insecure_cookie && !https_origin);
    match env::args_os().nth(1) {
        Some(arg) if arg == "--community" => return Feature::Community.serve(origin).await,
        Some(arg) if arg == "--learning" => return Feature::Learning.serve(origin).await,
        Some(arg) if arg == "--teaching" => return Feature::Teaching.serve(origin).await,
        Some(_) => {
            return Err("usage: codenexus-web [--community | --learning | --teaching]".into())
        }
        None => {}
    }
    let bind = socket("CODENEXUS_WEB_BIND", "127.0.0.1:8080")?;
    let upstream = socket("CODENEXUS_WEB_UPSTREAM", "127.0.0.1:8081")?;
    if !upstream.ip().is_loopback() || upstream.port() == 0 {
        return Err("CODENEXUS_WEB_UPSTREAM must be a loopback socket address".into());
    }
    let static_dir = PathBuf::from(
        optional_setting("CODENEXUS_WEB_STATIC_DIR")?.unwrap_or_else(|| "prototype".into()),
    );
    let files = static_files(&static_dir)?;
    let peers = setting("CODENEXUS_WEB_RATE_PEERS", 16_384, 100_000)?;
    let limits = Arc::new(Limits {
        trusted_proxy: optional_setting("CODENEXUS_WEB_TRUSTED_PROXY")?
            .map(|value| value.parse::<IpAddr>().map(|ip| ip.to_canonical()))
            .transpose()?,
        https_origin,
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
    let internal_auth =
        optional_setting("CODENEXUS_INTERNAL_AUTH_TOKEN")?.filter(|value| !value.is_empty());
    if let Some(token) = &internal_auth {
        validate_secret_token("CODENEXUS_INTERNAL_AUTH_TOKEN", token)?;
    }
    let proxy = Proxy::new(
        upstream,
        setting("CODENEXUS_WEB_POLL_UPSTREAM", 4096, 100_000)?,
        setting("CODENEXUS_WEB_OTHER_UPSTREAM", 128, 100_000)?,
        internal_auth.as_deref(),
    )?;
    let db_url = env::var("CODENEXUS_DATABASE_URL")?;
    let cache_ttl_ms = setting_or_zero("CODENEXUS_SESSION_CACHE_TTL_MS", 0, 10_000)?;
    let browser = BrowserService::new(
        &db_url,
        setting("CODENEXUS_WEB_STORE_WORKERS", 4, 32)?,
        setting("CODENEXUS_WEB_STORE_QUEUE", 64, 4096)?,
        Duration::from_millis(cache_ttl_ms),
    )?;
    let samples = sample_proxy()?;
    let mut router = personal::router()
        .merge(practice_experience::router())
        .merge(rankings::router())
        .merge(realtime::router())
        .merge(api_keys::router())
        .merge(ai::router())
        .merge(community::router())
        .merge(intelligence::router())
        .merge(homework::router())
        .merge(problem_similarity::router())
        .merge(authoring::router())
        .merge(rosters::router())
        .merge(teaching::router())
        .merge(tracks::router())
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
    let env_allow_reg = optional_bool_setting("CODENEXUS_ALLOW_SELF_REGISTRATION")?;
    let env_guest_access = optional_bool_setting("CODENEXUS_GUEST_PUBLIC_ACCESS")?;
    let initial_policy = browser
        .dispatch(move |store| {
            if env_allow_reg.is_some() || env_guest_access.is_some() {
                store.set_site_policy_trusted(env_allow_reg, env_guest_access)
            } else {
                store.site_policy()
            }
        })
        .await
        .unwrap_or_default();
    let scans = ScanBackend::configured(std::env::var("CODENEXUS_ANALYSIS_MODE"))
        .ok()
        .map(Arc::new);
    let analysis_mode = match scans.as_deref() {
        Some(ScanBackend::Local) => "local",
        Some(ScanBackend::Remote { .. }) => "remote",
        None => match optional_setting("CODENEXUS_ANALYSIS_MODE")?.as_deref() {
            Some("off") => "off",
            _ => "invalid",
        },
    };
    let ai_config = ai::AiProviderConfig::from_env();
    let cache = SharedCache::from_env()?;
    let services = ServiceModes {
        community: Feature::Community.configured_mode()?,
        learning: Feature::Learning.configured_mode()?,
        teaching: Feature::Teaching.configured_mode()?,
        analysis: analysis_mode,
        ai: ai_config.mode_label(),
        samples: if samples.is_some() { "remote" } else { "off" },
        redis: if cache.is_enabled() { "enabled" } else { "off" },
    };
    let web_state = WebState {
        browser,
        cache,
        analysis: analysis::Model::from_env(),
        scans,
        ai: ai_config,
        services,
        origin,
        site_policy: Arc::new(std::sync::RwLock::new(initial_policy)),
        gateway: Arc::new(GatewayState {
            proxy,
            samples,
            static_files: files,
        }),
    };
    let introspect_tokens: Arc<Vec<(&'static str, [u8; 32])>> = Arc::new(
        [
            (
                codenexus_community::SERVICE_CONFIG.token_header,
                "CODENEXUS_COMMUNITY_TOKEN",
            ),
            (
                codenexus_learning::SERVICE_CONFIG.token_header,
                "CODENEXUS_LEARNING_TOKEN",
            ),
            (
                codenexus_teaching::SERVICE_CONFIG.token_header,
                "CODENEXUS_TEACHING_TOKEN",
            ),
        ]
        .into_iter()
        .filter_map(|(hdr, key)| {
            optional_setting(key)
                .ok()
                .flatten()
                .filter(|v| !v.is_empty())
                .map(|tok| (hdr, Sha256::digest(tok.as_bytes()).into()))
        })
        .collect(),
    );
    let internal_router = Router::new()
        .route(
            "/internal/v2/auth/introspect",
            post(internal_auth_introspect),
        )
        .layer(axum::Extension(introspect_tokens));
    let purge_browser = web_state.browser.clone();
    let contest_scheduler_browser = web_state.browser.clone();
    let router = router
        .layer(middleware::from_fn(api_errors::format_response))
        .merge(internal_router)
        .merge(Feature::Community.gateway_routes(&web_state, &db_url)?)
        .merge(Feature::Learning.gateway_routes(&web_state, &db_url)?)
        .merge(Feature::Teaching.gateway_routes(&web_state, &db_url)?)
        .merge(browser::router())
        .fallback(legacy_or_static)
        .layer(middleware::from_fn_with_state(
            web_state.clone(),
            enforce_site_policy,
        ))
        .layer(middleware::from_fn_with_state(
            web_state.clone(),
            api_keys::enforce_api_key_scope,
        ))
        .layer(middleware::from_fn_with_state(limits, admit))
        .with_state(web_state);
    // Periodically purge expired sessions so `codenexus_v2_sessions` never grows unboundedly.
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(600));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            match purge_browser
                .dispatch(|store| store.purge_expired_sessions())
                .await
            {
                Ok(purged) if purged > 0 => {
                    tracing::info!(purged, "purged expired sessions");
                }
                Ok(_) => {}
                Err(status) => {
                    tracing::warn!(%status, "periodic session purge skipped");
                }
            }
        }
    });

    // Automated Contest Lifecycle Scheduler: auto-unfreeze/settle ended contests every 15s.
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(15));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            match contest_scheduler_browser
                .dispatch(|store| store.auto_settle_ended_contests())
                .await
            {
                Ok(settled) if !settled.is_empty() => {
                    tracing::info!(contests = ?settled, "auto-unfroze/settled ended contests");
                }
                Ok(_) => {}
                Err(status) => {
                    tracing::warn!(%status, "contest auto-settlement tick skipped");
                }
            }
        }
    });

    let listener = NoDelayListener(TcpListener::bind(bind).await?);
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<PeerAddr>(),
    )
    .with_graceful_shutdown(codenexus_core::runtime::shutdown_signal())
    .await?;
    Ok(())
}

type IntrospectTokens = Arc<Vec<(&'static str, [u8; 32])>>;

async fn internal_auth_introspect(
    State(state): State<WebState>,
    axum::Extension(tokens): axum::Extension<IntrospectTokens>,
    ConnectInfo(PeerAddr(peer)): ConnectInfo<PeerAddr>,
    headers: HeaderMap,
    axum::Json(payload): axum::Json<serde_json::Value>,
) -> Response {
    if !peer.ip().to_canonical().is_loopback() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let authorized = tokens.iter().any(|(hdr, expected)| {
        let mut values = headers.get_all(*hdr).iter();
        values
            .next()
            .filter(|_| values.next().is_none())
            .is_some_and(|v| ct_eq(&Sha256::digest(v.as_bytes()), expected))
    });
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(token) = payload.get("token").and_then(|v| v.as_str()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !browser::valid_token(token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match state.browser.resolve_principal(token).await {
        Ok(Some(principal)) => {
            let role = match principal.role() {
                Role::Student => "student",
                Role::Teacher => "teacher",
            };
            axum::Json(TrustedPrincipalHeader {
                id: principal.id().to_owned(),
                role: role.to_owned(),
            })
            .into_response()
        }
        Ok(None) => StatusCode::UNAUTHORIZED.into_response(),
        Err(status) => status.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_writes_require_one_exact_origin_and_valid_fetch_site() {
        let trusted = origin("https://practice.example").unwrap();
        let mut headers = HeaderMap::new();
        assert!(!same_origin(&headers, &trusted));
        headers.append(header::ORIGIN, trusted.clone());
        assert!(same_origin(&headers, &trusted));
        headers.insert(SEC_FETCH_SITE, HeaderValue::from_static("same-origin"));
        assert!(same_origin(&headers, &trusted));
        headers.insert(SEC_FETCH_SITE, HeaderValue::from_static("cross-site"));
        assert!(!same_origin(&headers, &trusted));
        headers.insert(SEC_FETCH_SITE, HeaderValue::from_static("same-site"));
        assert!(!same_origin(&headers, &trusted));
        headers.insert(SEC_FETCH_SITE, HeaderValue::from_static("same-origin"));
        headers.append(SEC_FETCH_SITE, HeaderValue::from_static("same-origin"));
        assert!(!same_origin(&headers, &trusted));
        headers.remove(SEC_FETCH_SITE);
        headers.append(header::ORIGIN, trusted.clone());
        assert!(!same_origin(&headers, &trusted));
        assert!(origin("https://practice.example/").is_err());
        assert!(origin("http://practice.example").is_err());
        assert!(origin("http://localhost:8080").is_ok());
        assert!(origin_with_policy("http://192.168.1.50:8080", false).is_err());
        assert!(origin_with_policy("http://192.168.1.50:8080", true).is_ok());
        assert!(origin_with_policy("http://8.8.8.8:8080", true).is_err());
    }

    #[test]
    fn static_path_blocks_traversal_and_dotfiles() {
        assert!(valid_static_path("/"));
        assert!(valid_static_path("/app.js"));
        assert!(valid_static_path("/assets/logo.svg"));
        assert!(!valid_static_path("/../Cargo.toml"));
        assert!(!valid_static_path("/%2e%2e/Cargo.toml"));
        assert!(!valid_static_path("/.env"));
        assert!(!valid_static_path("/.git/config"));
        assert!(!valid_static_path("/sub/.hidden"));
        assert!(!valid_static_path("/foo\\bar"));
        assert!(!valid_static_path("/%ZZ"));
    }

    #[test]
    fn security_headers_differentiate_api_app_and_hsts() {
        let mut api_res = empty(StatusCode::OK);
        apply_security_headers(&mut api_res, true, true);
        assert_eq!(api_res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(api_res.headers()[header::X_FRAME_OPTIONS], "DENY");
        assert_eq!(api_res.headers()[header::REFERRER_POLICY], "same-origin");
        assert_eq!(api_res.headers()[header::CONTENT_SECURITY_POLICY], API_CSP);
        assert_eq!(
            api_res.headers()[header::STRICT_TRANSPORT_SECURITY],
            HSTS_HEADER
        );

        let mut app_res = empty(StatusCode::OK);
        apply_security_headers(&mut app_res, false, false);
        assert_eq!(app_res.headers()[header::CONTENT_SECURITY_POLICY], APP_CSP);
        assert!(!app_res
            .headers()
            .contains_key(header::STRICT_TRANSPORT_SECURITY));
    }

    #[test]
    fn only_a_trusted_peer_can_assert_a_single_client_ip() {
        let proxy = IpAddr::from([127, 0, 0, 1]);
        let client = IpAddr::from([192, 0, 2, 1]);
        let claimed = IpAddr::from([198, 51, 100, 1]);
        let limits = Limits {
            trusted_proxy: Some(proxy),
            https_origin: false,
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
