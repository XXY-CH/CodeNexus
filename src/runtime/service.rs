//! Reusable HTTP service, session authentication, error envelope, and database
//! worker pool building blocks shared across standalone domain services
//! (`codenexus-web`, `codenexus-community`, `codenexus-learning`, `codenexus-teaching`).

use std::{
    collections::HashMap,
    env,
    net::SocketAddr,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, LazyLock, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

use axum::{
    extract::{FromRequest, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use percent_encoding::percent_decode_str;
use rand_core::{OsRng, RngCore};
use serde::de::DeserializeOwned;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, sync::oneshot, time::timeout};
use url::{Host, Url};

use super::{shutdown_signal, Result};
use crate::identity::{ct_eq, Principal, Role};
use codenexus_contracts::{TrustedPrincipalHeader, PRINCIPAL_HEADER};

pub const MAX_ID_BYTES: usize = 4096;

const HOST_SESSION_COOKIE: &str = "__Host-codenexus_session";
const HOST_COOKIE_ATTRIBUTES: &str = "Path=/; Secure; HttpOnly; SameSite=Lax";
const LAN_SESSION_COOKIE: &str = "codenexus_session";
const LAN_COOKIE_ATTRIBUTES: &str = "Path=/; HttpOnly; SameSite=Lax";
const SESSION_CACHE_MAX_ENTRIES: usize = 16_384;
const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

static INSTANCE: LazyLock<u64> = LazyLock::new(|| OsRng.next_u64());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub struct ErrorCode(pub &'static str);

pub async fn format_response(request: Request, next: Next) -> Response {
    formatted(next.run(request).await)
}

pub fn formatted(mut response: Response) -> Response {
    let status = response.status();
    let id = format!(
        "{:016x}-{:016x}",
        *INSTANCE,
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    );
    if status.is_client_error() || status.is_server_error() {
        let fallback = match status {
            StatusCode::BAD_REQUEST => "invalid_request",
            StatusCode::UNAUTHORIZED => "unauthorized",
            StatusCode::FORBIDDEN => "forbidden",
            StatusCode::NOT_FOUND => "not_found",
            StatusCode::CONFLICT => "conflict",
            StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
            StatusCode::PAYLOAD_TOO_LARGE => "payload_too_large",
            StatusCode::REQUEST_TIMEOUT => "request_timeout",
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_media_type",
            StatusCode::UNPROCESSABLE_ENTITY => "unprocessable",
            StatusCode::TOO_MANY_REQUESTS => "rate_limited",
            StatusCode::SERVICE_UNAVAILABLE => "unavailable",
            _ => "request_failed",
        };
        let code = response
            .extensions()
            .get::<ErrorCode>()
            .map_or(fallback, |code| code.0);
        let body = Json(json!({"error":code,"request_id":id}))
            .into_response()
            .into_body();
        *response.body_mut() = body;
        response.headers_mut().remove(header::CONTENT_LENGTH);
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(
        "x-request-id",
        HeaderValue::from_str(&id).expect("hex request ID"),
    );
    response
}

pub async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CookieMode {
    HostSecure,
    LanInsecure,
}

impl CookieMode {
    fn name(self) -> &'static str {
        match self {
            Self::HostSecure => HOST_SESSION_COOKIE,
            Self::LanInsecure => LAN_SESSION_COOKIE,
        }
    }

    fn attributes(self) -> &'static str {
        match self {
            Self::HostSecure => HOST_COOKIE_ATTRIBUTES,
            Self::LanInsecure => LAN_COOKIE_ATTRIBUTES,
        }
    }
}

static COOKIE_MODE: OnceLock<CookieMode> = OnceLock::new();

pub fn configure_cookie_mode(allow_insecure_http: bool) {
    let mode = if allow_insecure_http {
        CookieMode::LanInsecure
    } else {
        CookieMode::HostSecure
    };
    let _ = COOKIE_MODE.set(mode);
}

fn cookie_mode() -> CookieMode {
    COOKIE_MODE.get().copied().unwrap_or(CookieMode::HostSecure)
}

enum SessionCookie<'a> {
    Missing,
    Invalid,
    Token(&'a str),
}

#[inline]
pub fn valid_token(token: &str) -> bool {
    crate::api_keys::is_valid_bearer_token(token)
}

#[inline]
pub fn valid_cookie_token(token: &str) -> bool {
    crate::api_keys::is_valid_session_token(token)
}

fn session_cookie_with_mode(headers: &HeaderMap, mode: CookieMode) -> SessionCookie<'_> {
    let cookie_name = mode.name();
    let mut result = SessionCookie::Missing;
    for pair in headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
    {
        let pair = pair.trim();
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if name.trim() == cookie_name {
            if !matches!(result, SessionCookie::Missing) || !valid_cookie_token(value) {
                return SessionCookie::Invalid;
            }
            result = SessionCookie::Token(value);
        }
    }
    result
}

pub fn session_token(headers: &HeaderMap) -> Option<&str> {
    match session_cookie_with_mode(headers, cookie_mode()) {
        SessionCookie::Token(token) => Some(token),
        SessionCookie::Missing | SessionCookie::Invalid => None,
    }
}

pub fn same_origin(headers: &HeaderMap, trusted: &HeaderValue) -> bool {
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

pub fn authenticated_token<'a>(
    headers: &'a HeaderMap,
    trusted_origin: &HeaderValue,
    method: &Method,
) -> std::result::Result<&'a str, StatusCode> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    if let Some(value) = values.next() {
        return value
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|token| values.next().is_none() && valid_token(token))
            .ok_or(StatusCode::UNAUTHORIZED);
    }

    let token = session_token(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if method != Method::GET && method != Method::HEAD && !same_origin(headers, trusted_origin) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(token)
}

pub fn optional_token(request: &Request) -> Option<String> {
    if let Some(auth) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| !t.is_empty())
    {
        return Some(auth.to_owned());
    }
    session_token(request.headers()).map(str::to_owned)
}

pub fn encode_principal_header(principal: &Principal) -> Option<HeaderValue> {
    let role = match principal.role() {
        Role::Student => "student",
        Role::Teacher => "teacher",
    };
    let encoded = TrustedPrincipalHeader {
        id: principal.id().to_owned(),
        role: role.to_owned(),
    }
    .encode()?;
    HeaderValue::from_str(&encoded).ok()
}

pub fn principal_from_headers(headers: &HeaderMap) -> Option<Principal> {
    let mut values = headers.get_all(PRINCIPAL_HEADER).iter();
    let raw = values.next()?.to_str().ok()?;
    if values.next().is_some() {
        return None;
    }
    let parsed = TrustedPrincipalHeader::decode(raw)?;
    match parsed.role.as_str() {
        "student" => Some(Principal::from_active_session(parsed.id, Role::Student)),
        "teacher" => Some(Principal::from_active_session(parsed.id, Role::Teacher)),
        _ => None,
    }
}

pub fn set_session_cookie(response: &mut Response, token: Option<&str>) {
    let mode = cookie_mode();
    let name = mode.name();
    let attrs = mode.attributes();
    let value = match token {
        Some(token) => format!("{name}={token}; {attrs}"),
        None => format!("{name}=; {attrs}; Max-Age=0"),
    };
    let mut value = HeaderValue::from_str(&value).expect("validated session cookie");
    value.set_sensitive(true);
    response.headers_mut().insert(header::SET_COOKIE, value);
}

pub fn valid_escapes(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return false;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

pub fn valid_id(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.contains('\0')
}

pub fn decoded_query_param(
    query: Option<&str>,
    key: &str,
) -> std::result::Result<Option<String>, StatusCode> {
    let Some(query) = query else {
        return Ok(None);
    };
    for pair in query.split('&') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        if name == key {
            let decoded = percent_decode_str(value)
                .decode_utf8()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            return Ok(Some(decoded.into_owned()));
        }
    }
    Ok(None)
}

pub async fn parse_json_body<T: DeserializeOwned, S: Send + Sync>(
    state: &S,
    request: Request,
) -> std::result::Result<T, StatusCode> {
    timeout(
        Duration::from_secs(5),
        Json::<T>::from_request(request, state),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map(|Json(value)| value)
    .map_err(|rejection| match rejection.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    })
}

pub fn optional_setting(name: &str) -> Result<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn bool_setting(name: &str) -> Result<bool> {
    match optional_setting(name)?.as_deref() {
        None | Some("") | Some("0") | Some("false") | Some("FALSE") => Ok(false),
        Some("1") | Some("true") | Some("TRUE") => Ok(true),
        Some(_) => Err(format!("{name} must be 0, 1, false, or true").into()),
    }
}

pub fn setting(name: &str, default: usize, max: usize) -> Result<usize> {
    let value = optional_setting(name)?
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(default);
    if !(1..=max).contains(&value) {
        return Err(format!("{name} must be between 1 and {max}").into());
    }
    Ok(value)
}

pub fn setting_or_zero(name: &str, default: u64, max: u64) -> Result<u64> {
    let value = optional_setting(name)?
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(default);
    if value > max {
        return Err(format!("{name} must be between 0 and {max}").into());
    }
    Ok(value)
}

pub fn optional_bool_setting(name: &str) -> Result<Option<bool>> {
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

pub fn origin_with_policy(value: &str, allow_insecure_http: bool) -> Result<(HeaderValue, bool)> {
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

pub fn socket(name: &str, default: &str) -> Result<SocketAddr> {
    Ok(optional_setting(name)?
        .as_deref()
        .unwrap_or(default)
        .parse()?)
}

pub fn validate_secret_token(name: &str, token: &str) -> Result<()> {
    if !(32..=256).contains(&token.len()) || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(format!("{name} must contain 32 to 256 visible ASCII characters").into());
    }
    Ok(())
}

/// Trait implemented by domain stores (`Store`, `CommunityStore`, `LearningStore`, `TeachingStore`)
/// so every service shares the same bounded connection pool and session validation pipeline.
pub trait SessionStore: Sized + Send + 'static {
    fn connect_for_reads(url: &str) -> Result<Self>;
    fn session_principal(&mut self, token: &str) -> Result<Option<Principal>>;
    fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool>;
}

struct CachedSession {
    principal: Principal,
    expires_at: Instant,
}

struct SessionCache {
    ttl: Duration,
    entries: Mutex<HashMap<[u8; 32], CachedSession>>,
}

impl SessionCache {
    fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn key(token: &str) -> [u8; 32] {
        Sha256::digest(token.as_bytes()).into()
    }

    fn get(&self, token: &str) -> Option<Principal> {
        let key = Self::key(token);
        let now = Instant::now();
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries.get(&key) {
            if entry.expires_at > now {
                return Some(entry.principal.clone());
            }
            entries.remove(&key);
        }
        None
    }

    fn insert(&self, token: &str, principal: &Principal) {
        let key = Self::key(token);
        let now = Instant::now();
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() >= SESSION_CACHE_MAX_ENTRIES {
            entries.retain(|_, entry| entry.expires_at > now);
            if entries.len() >= SESSION_CACHE_MAX_ENTRIES {
                let mut by_exp: Vec<([u8; 32], Instant)> =
                    entries.iter().map(|(k, v)| (*k, v.expires_at)).collect();
                by_exp.sort_unstable_by_key(|(_, exp)| *exp);
                let evict_count = (SESSION_CACHE_MAX_ENTRIES / 4).max(1);
                for (k, _) in by_exp.into_iter().take(evict_count) {
                    entries.remove(&k);
                }
            }
        }
        entries.insert(
            key,
            CachedSession {
                principal: principal.clone(),
                expires_at: now + self.ttl,
            },
        );
    }

    fn invalidate(&self, token: &str) {
        let key = Self::key(token);
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
    }

    fn invalidate_account(&self, account_id: &str) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, entry| entry.principal.id() != account_id);
    }

    fn clear_all(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

#[derive(Clone)]
pub struct CoreAuthIntrospector {
    client: reqwest::Client,
    url: String,
    token_header: &'static str,
    service_token: String,
}

impl CoreAuthIntrospector {
    pub fn from_env(token_header: &'static str, service_token: &str) -> Result<Option<Self>> {
        let Some(raw) = optional_setting("CODENEXUS_CORE_AUTH_URL")? else {
            return Ok(None);
        };
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Ok(None);
        }
        let parsed = Url::parse(trimmed)?;
        let loopback = match parsed.host() {
            Some(Host::Domain(host)) => host == "localhost",
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        if parsed.scheme() != "http" || !loopback {
            return Err("CODENEXUS_CORE_AUTH_URL must be a loopback http:// URL".into());
        }
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(3))
            .build()?;
        Ok(Some(Self {
            client,
            url: format!("{trimmed}/internal/v2/auth/introspect"),
            token_header,
            service_token: service_token.to_owned(),
        }))
    }

    pub async fn introspect(
        &self,
        bearer_token: &str,
    ) -> std::result::Result<Option<Principal>, StatusCode> {
        let resp = self
            .client
            .post(&self.url)
            .header(self.token_header, &self.service_token)
            .json(&json!({ "token": bearer_token }))
            .send()
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let parsed: TrustedPrincipalHeader = resp
            .json()
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        match parsed.role.as_str() {
            "student" => Ok(Some(Principal::from_active_session(
                parsed.id,
                Role::Student,
            ))),
            "teacher" => Ok(Some(Principal::from_active_session(
                parsed.id,
                Role::Teacher,
            ))),
            _ => Err(StatusCode::SERVICE_UNAVAILABLE),
        }
    }
}

type PoolJob<S> = Box<dyn FnOnce(&mut Option<S>, &str) + Send>;

pub struct ServicePool<S: SessionStore> {
    jobs: mpsc::SyncSender<PoolJob<S>>,
    session_cache: Option<Arc<SessionCache>>,
    introspector: Option<Arc<CoreAuthIntrospector>>,
}

impl<S: SessionStore> Clone for ServicePool<S> {
    fn clone(&self) -> Self {
        Self {
            jobs: self.jobs.clone(),
            session_cache: self.session_cache.clone(),
            introspector: self.introspector.clone(),
        }
    }
}

impl<S: SessionStore> ServicePool<S> {
    pub fn new(
        thread_prefix: &str,
        url: &str,
        workers: usize,
        queue: usize,
        cache_ttl: Duration,
    ) -> Result<Self> {
        if workers == 0 || queue == 0 {
            return Err("service database workers and queue must be positive".into());
        }
        let (jobs, receive) = mpsc::sync_channel::<PoolJob<S>>(queue);
        let receive = Arc::new(Mutex::new(receive));
        for i in 0..workers {
            let receive = receive.clone();
            let url = url.to_owned();
            thread::Builder::new()
                .name(format!("{thread_prefix}-{i}"))
                .spawn(move || {
                    let mut connection = None;
                    loop {
                        let job = receive.lock().unwrap_or_else(|err| err.into_inner()).recv();
                        let Ok(job) = job else { break };
                        job(&mut connection, &url);
                    }
                })?;
        }
        let session_cache = (!cache_ttl.is_zero()).then(|| Arc::new(SessionCache::new(cache_ttl)));
        Ok(Self {
            jobs,
            session_cache,
            introspector: None,
        })
    }

    pub fn with_introspector(mut self, introspector: Option<CoreAuthIntrospector>) -> Self {
        self.introspector = introspector.map(Arc::new);
        self
    }

    /// Creates a lightweight pool with zero worker threads or database
    /// connections. Used by the gateway to mount authoritative route tables
    /// in `remote` or `off` modes where middleware intercepts every request.
    pub fn disconnected() -> Self {
        let (jobs, _closed) = mpsc::sync_channel::<PoolJob<S>>(1);
        Self {
            jobs,
            session_cache: None,
            introspector: None,
        }
    }

    pub async fn dispatch<T: Send + 'static>(
        &self,
        action: impl FnOnce(&mut S) -> Result<T> + Send + 'static,
    ) -> std::result::Result<T, StatusCode> {
        let (reply, result) = oneshot::channel();
        let unavailable = StatusCode::SERVICE_UNAVAILABLE;
        self.jobs
            .try_send(Box::new(move |connection, url| {
                if reply.is_closed() {
                    return;
                }
                let result = match connection.as_mut() {
                    Some(store) => action(store),
                    None => {
                        S::connect_for_reads(url).and_then(|store| action(connection.insert(store)))
                    }
                };
                if let Err(ref err) = result {
                    if err.is::<postgres::Error>() || err.is::<std::io::Error>() {
                        *connection = None;
                    }
                }
                let _ = reply.send(result);
            }))
            .map_err(|_| unavailable)?;
        match timeout(Duration::from_secs(30), result).await {
            Ok(Ok(Ok(value))) => Ok(value),
            _ => Err(unavailable),
        }
    }

    pub fn invalidate_token(&self, token: &str) {
        if let Some(cache) = &self.session_cache {
            cache.invalidate(token);
        }
    }

    pub fn invalidate_account_sessions(&self, account_id: &str) {
        if let Some(cache) = &self.session_cache {
            cache.invalidate_account(account_id);
        }
    }

    pub fn invalidate_cached_sessions(&self) {
        if let Some(cache) = &self.session_cache {
            cache.clear_all();
        }
    }

    pub async fn dispatch_with_principal<T: Send + 'static>(
        &self,
        principal: Principal,
        action: impl FnOnce(&mut S, &Principal) -> Result<T> + Send + 'static,
    ) -> std::result::Result<T, StatusCode> {
        self.dispatch(move |store| action(store, &principal)).await
    }

    /// Resolve an authenticated `Principal` from:
    /// 1. Gateway-verified `x-codenexus-principal` header (zero cross-DB SQL).
    /// 2. Core `/internal/v2/auth/introspect` when `CODENEXUS_CORE_AUTH_URL` is configured.
    /// 3. Legacy single-DB session lookup when neither is present.
    pub async fn resolve_request_principal(
        &self,
        headers: &HeaderMap,
        trusted_origin: &HeaderValue,
        method: &Method,
    ) -> std::result::Result<Principal, StatusCode> {
        if let Some(principal) = principal_from_headers(headers) {
            return Ok(principal);
        }
        let token = authenticated_token(headers, trusted_origin, method)?.to_owned();
        if let Some(introspector) = &self.introspector {
            return introspector
                .introspect(&token)
                .await?
                .ok_or(StatusCode::UNAUTHORIZED);
        }
        let cache = self.session_cache.clone();
        self.dispatch(move |store| {
            if let Some(principal) = cache.as_ref().and_then(|cache| cache.get(&token)) {
                if store.session_still_active(&token, principal.id())? {
                    return Ok(Some(principal));
                }
            }
            let principal = store.session_principal(&token)?;
            match principal {
                Some(principal) => {
                    if let Some(cache) = &cache {
                        cache.insert(&token, &principal);
                    }
                    Ok(Some(principal))
                }
                None => {
                    if let Some(cache) = &cache {
                        cache.invalidate(&token);
                    }
                    Ok(None)
                }
            }
        })
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)
    }

    pub async fn dispatch_request_authenticated<T: Send + 'static>(
        &self,
        headers: &HeaderMap,
        trusted_origin: &HeaderValue,
        method: &Method,
        action: impl FnOnce(&mut S, &Principal) -> Result<T> + Send + 'static,
    ) -> std::result::Result<T, StatusCode> {
        let principal = self
            .resolve_request_principal(headers, trusted_origin, method)
            .await?;
        self.dispatch_with_principal(principal, action).await
    }

    /// Resolve an optional `Principal` for endpoints that allow anonymous reads.
    pub async fn resolve_optional_principal(
        &self,
        headers: &HeaderMap,
    ) -> std::result::Result<Option<Principal>, StatusCode> {
        if let Some(principal) = principal_from_headers(headers) {
            return Ok(Some(principal));
        }
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .or_else(|| session_token(headers).map(str::to_owned));
        let Some(token) = token else {
            return Ok(None);
        };
        if let Some(introspector) = &self.introspector {
            return introspector.introspect(&token).await;
        }
        self.dispatch(move |store| store.session_principal(&token))
            .await
    }

    pub async fn dispatch_authenticated<T: Send + 'static>(
        &self,
        token: &str,
        action: impl FnOnce(&mut S, &Principal) -> Result<T> + Send + 'static,
    ) -> std::result::Result<T, StatusCode> {
        let cache = self.session_cache.clone();
        let token = token.to_owned();
        self.dispatch(move |store| {
            if let Some(principal) = cache.as_ref().and_then(|cache| cache.get(&token)) {
                if store.session_still_active(&token, principal.id())? {
                    return action(store, &principal).map(Some);
                }
            }
            let principal = store.session_principal(&token)?;
            match principal {
                Some(principal) => {
                    if let Some(cache) = &cache {
                        cache.insert(&token, &principal);
                    }
                    action(store, &principal).map(Some)
                }
                None => {
                    if let Some(cache) = &cache {
                        cache.invalidate(&token);
                    }
                    Ok(None)
                }
            }
        })
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)
    }
}

#[derive(Clone)]
pub struct ServiceAuth {
    header: &'static str,
    digest: [u8; 32],
}

impl ServiceAuth {
    pub fn new(header: &'static str, token: &HeaderValue) -> Self {
        Self {
            header,
            digest: Sha256::digest(token.as_bytes()).into(),
        }
    }
}

pub async fn authorize_internal(
    State(auth): State<ServiceAuth>,
    request: Request,
    next: Next,
) -> Response {
    let mut values = request.headers().get_all(auth.header).iter();
    let Some(token) = values.next() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if values.next().is_some() || !ct_eq(&Sha256::digest(token.as_bytes()), &auth.digest) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(request).await
}

pub struct StandaloneServiceConfig {
    pub service_name: &'static str,
    pub env_prefix: &'static str,
    pub default_addr: &'static str,
    pub token_header: &'static str,
}

pub fn init_service_origin() -> Result<HeaderValue> {
    let allow_insecure_cookie = bool_setting("CODENEXUS_ALLOW_INSECURE_COOKIE")?;
    let (origin, https_origin) =
        origin_with_policy(&env::var("CODENEXUS_WEB_ORIGIN")?, allow_insecure_cookie)?;
    configure_cookie_mode(allow_insecure_cookie && !https_origin);
    Ok(origin)
}

pub async fn serve_standalone<S, F>(
    config: StandaloneServiceConfig,
    origin: HeaderValue,
    build_router: F,
) -> Result<()>
where
    S: SessionStore,
    F: FnOnce(ServicePool<S>, HeaderValue) -> Router,
{
    let addr_key = format!("CODENEXUS_{}_ADDR", config.env_prefix);
    let addr = socket(&addr_key, config.default_addr)?;
    if !addr.ip().is_loopback() || addr.port() == 0 {
        return Err(format!("{addr_key} must be a loopback socket address").into());
    }
    let token_key = format!("CODENEXUS_{}_TOKEN", config.env_prefix);
    let token = env::var(&token_key)?;
    validate_secret_token(&token_key, &token)?;
    let mut token_header = HeaderValue::from_str(&token)?;
    token_header.set_sensitive(true);
    let auth = ServiceAuth::new(config.token_header, &token_header);

    let db_key = format!("CODENEXUS_{}_DATABASE_URL", config.env_prefix);
    let db_url = env::var(&db_key).or_else(|_| env::var("CODENEXUS_DATABASE_URL"))?;
    let workers = setting(
        &format!("CODENEXUS_{}_STORE_WORKERS", config.env_prefix),
        4,
        32,
    )?;
    let queue = setting(
        &format!("CODENEXUS_{}_STORE_QUEUE", config.env_prefix),
        64,
        4096,
    )?;
    let pool = ServicePool::<S>::new(config.service_name, &db_url, workers, queue, Duration::ZERO)?
        .with_introspector(CoreAuthIntrospector::from_env(config.token_header, &token)?);
    let router = build_router(pool, origin)
        .layer(middleware::from_fn(format_response))
        .layer(middleware::from_fn_with_state(auth, authorize_internal))
        .route("/healthz", get(|| async { StatusCode::OK }));
    axum::serve(TcpListener::bind(addr).await?, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}
