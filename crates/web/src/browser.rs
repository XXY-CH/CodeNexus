use std::{
    collections::HashMap,
    sync::{mpsc, Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use axum::{
    body::to_bytes,
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use codenexus_core::{
    identity::{zeroize_string, Principal, Role},
    runtime::{store::Store, Result},
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::{sync::oneshot, time::timeout};

use super::{same_origin, LegacyRoute, WebState};

const HOST_SESSION_COOKIE: &str = "__Host-codenexus_session";
const HOST_COOKIE_ATTRIBUTES: &str = "Path=/; Secure; HttpOnly; SameSite=Lax";
const LAN_SESSION_COOKIE: &str = "codenexus_session";
const LAN_COOKIE_ATTRIBUTES: &str = "Path=/; HttpOnly; SameSite=Lax";
const SESSION_CACHE_MAX_ENTRIES: usize = 16_384;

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

pub(super) fn configure_cookie_mode(allow_insecure_http: bool) {
    codenexus_core::runtime::service::configure_cookie_mode(allow_insecure_http);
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
pub(super) fn valid_token(token: &str) -> bool {
    codenexus_core::api_keys::is_valid_bearer_token(token)
}

#[inline]
fn valid_cookie_token(token: &str) -> bool {
    codenexus_core::api_keys::is_valid_session_token(token)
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

fn session_cookie(headers: &HeaderMap) -> SessionCookie<'_> {
    session_cookie_with_mode(headers, cookie_mode())
}

pub(super) fn session_token(headers: &HeaderMap) -> Option<&str> {
    match session_cookie(headers) {
        SessionCookie::Token(token) => Some(token),
        SessionCookie::Missing | SessionCookie::Invalid => None,
    }
}

pub(super) fn authenticated_token<'a>(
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

fn set_session_cookie_with_mode(response: &mut Response, token: Option<&str>, mode: CookieMode) {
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

fn set_session_cookie(response: &mut Response, token: Option<&str>) {
    set_session_cookie_with_mode(response, token, cookie_mode());
}

enum SessionAction {
    Inspect,
    Revoke,
}

impl SessionAction {
    fn execute(self, store: &mut Store, token: &str) -> Result<Option<Principal>> {
        match self {
            Self::Inspect => store.session_principal(token),
            Self::Revoke => {
                store.close_session(token)?;
                Ok(None)
            }
        }
    }
}

struct CachedSession {
    principal: Principal,
    expires_at: Instant,
}

/// Optional bounded short-TTL session cache keyed by SHA-256 of the bearer token
/// (never stores raw bearer tokens in memory). Disabled by default (`ttl == 0`) so
/// the full account lookup runs on each request. Hits still check session revocation.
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
                // Evict the oldest 25% of entries to avoid a full-cache thundering herd.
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

type Job = Box<dyn FnOnce(&mut Option<Store>, &str) + Send>;

#[derive(Clone)]
pub(super) struct BrowserService {
    jobs: mpsc::SyncSender<Job>,
    session_cache: Option<Arc<SessionCache>>,
}

impl BrowserService {
    pub(super) fn new(
        url: &str,
        workers: usize,
        queue: usize,
        cache_ttl: Duration,
    ) -> Result<Self> {
        if workers == 0 || queue == 0 {
            return Err("browser database workers and queue must be positive".into());
        }
        let (jobs, receive) = mpsc::sync_channel::<Job>(queue);
        let receive = Arc::new(Mutex::new(receive));
        for i in 0..workers {
            let receive = receive.clone();
            let url = url.to_owned();
            thread::Builder::new()
                .name(format!("browser-session-{i}"))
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
        })
    }

    pub(super) async fn dispatch<T: Send + 'static>(
        &self,
        action: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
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
                    None => Store::connect_for_reads(url)
                        .and_then(|store| action(connection.insert(store))),
                };
                if let Err(ref err) = result {
                    // Only discard the pooled Postgres connection (and its cached prepared
                    // statements) on transport/database errors, not domain/validation errors.
                    if err.is::<postgres::Error>() || err.is::<std::io::Error>() {
                        *connection = None;
                    }
                }
                let _ = reply.send(result);
            }))
            .map_err(|_| unavailable)?;
        match timeout(Duration::from_secs(30), result).await {
            Ok(Ok(Ok(principal))) => Ok(principal),
            _ => Err(unavailable),
        }
    }

    pub(super) fn invalidate_account_sessions(&self, account_id: &str) {
        if let Some(cache) = &self.session_cache {
            cache.invalidate_account(account_id);
        }
    }

    #[allow(dead_code)]
    pub(super) fn invalidate_cached_sessions(&self) {
        if let Some(cache) = &self.session_cache {
            cache.clear_all();
        }
    }

    async fn dispatch_session(
        &self,
        token: &str,
        action: SessionAction,
    ) -> std::result::Result<Option<Principal>, StatusCode> {
        if let Some(cache) = &self.session_cache {
            // Always invalidate on Revoke and re-validate authoritative DB state on Inspect (bootstrap).
            cache.invalidate(token);
        }
        let token = token.to_owned();
        self.dispatch(move |store| action.execute(store, &token))
            .await
    }

    pub(super) async fn resolve_principal(
        &self,
        token: &str,
    ) -> std::result::Result<Option<Principal>, StatusCode> {
        let cache = self.session_cache.clone();
        let token = token.to_owned();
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
        .await
    }

    pub(super) async fn dispatch_authenticated<T: Send + 'static>(
        &self,
        token: &str,
        action: impl FnOnce(&mut Store, &Principal) -> Result<T> + Send + 'static,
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

pub(super) fn router() -> Router<WebState> {
    Router::new()
        .route("/v2/browser/students", post(register))
        .route("/v2/browser/session", post(login).delete(logout))
        .route("/v2/browser/bootstrap", get(bootstrap))
        .route_layer(middleware::from_fn(no_store))
}

pub(super) async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn register(State(state): State<WebState>, request: Request) -> Response {
    forward_credentials(&state, request, "/v2/students").await
}

async fn login(State(state): State<WebState>, request: Request) -> Response {
    let previous_token = session_token(request.headers()).map(str::to_owned);
    let response = forward_credentials(&state, request, "/v2/sessions").await;
    if !response.status().is_success() {
        return response;
    }
    if response.status() != StatusCode::OK {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    #[derive(Deserialize)]
    struct Session {
        token: String,
    }
    let Ok(Ok(body)) = timeout(Duration::from_secs(10), to_bytes(response.into_body(), 512)).await
    else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let Ok(mut session) = serde_json::from_slice::<Session>(&body) else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    if !valid_token(&session.token) {
        zeroize_string(&mut session.token);
        return StatusCode::BAD_GATEWAY.into_response();
    }
    // Revoke any previous session cookie on successful re-login to prevent session fixation residue.
    if let Some(mut previous) = previous_token {
        if previous != session.token {
            let _ = state
                .browser
                .dispatch_session(&previous, SessionAction::Revoke)
                .await;
        }
        zeroize_string(&mut previous);
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    set_session_cookie(&mut response, Some(&session.token));
    zeroize_string(&mut session.token);
    response
}

async fn forward_credentials(state: &WebState, mut request: Request, path: &str) -> Response {
    if !same_origin(request.headers(), &state.origin) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if request.uri().query().is_some() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    *request.uri_mut() = path.parse().expect("static upstream path");
    request.headers_mut().remove(header::COOKIE);
    request.headers_mut().remove(header::AUTHORIZATION);
    let mut response = state
        .gateway
        .proxy
        .forward(request, LegacyRoute::Credentials)
        .await;
    response.headers_mut().remove(header::SET_COOKIE);
    response
}

async fn logout(State(state): State<WebState>, headers: HeaderMap) -> Response {
    if !same_origin(&headers, &state.origin) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Some(token) = session_token(&headers) {
        if let Err(status) = state
            .browser
            .dispatch_session(token, SessionAction::Revoke)
            .await
        {
            return status.into_response();
        }
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    set_session_cookie(&mut response, None);
    response
}

async fn bootstrap(State(state): State<WebState>, headers: HeaderMap) -> Response {
    let (principal, clear) = match session_cookie(&headers) {
        SessionCookie::Missing => (None, false),
        SessionCookie::Invalid => (None, true),
        SessionCookie::Token(token) => {
            match state
                .browser
                .dispatch_session(token, SessionAction::Inspect)
                .await
            {
                Ok(principal) => {
                    let clear = principal.is_none();
                    (principal, clear)
                }
                Err(status) => return status.into_response(),
            }
        }
    };
    let policy = state.current_site_policy();
    let entries: &[&str] = match principal.as_ref().map(Principal::role) {
        Some(Role::Teacher) => &["practice", "classroom", "authoring", "contests"],
        Some(Role::Student) => &["practice", "classroom", "contests"],
        None if policy.guest_public_access => &["practice"],
        None => &[],
    };
    let viewer = match principal {
        Some(viewer) => {
            let role = match viewer.role() {
                Role::Student => "student",
                Role::Teacher => "teacher",
            };
            let privs = if viewer.role() == Role::Teacher {
                let p_clone = viewer.clone();
                state
                    .browser
                    .dispatch(move |store| store.viewer_privileges(&p_clone))
                    .await
                    .unwrap_or_default()
            } else {
                Default::default()
            };
            Some(json!({
                "id": viewer.id(),
                "role": role,
                "is_site_operator": privs.is_site_operator,
                "admin_schools": privs.admin_schools,
            }))
        }
        None => None,
    };
    let mut response = Json(json!({
        "viewer": viewer,
        "entries": entries,
        "policy": {
            "allow_self_registration": policy.allow_self_registration,
            "guest_public_access": policy.guest_public_access,
        }
    }))
    .into_response();
    if clear {
        set_session_cookie(&mut response, None);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

    #[test]
    fn fast_valid_token_matches_canonical_base64url_decode() {
        let valid = URL_SAFE_NO_PAD.encode([7u8; 32]);
        assert!(valid_token(&valid));
        assert!(!valid_token(&format!("{}Z", &valid[..42])));
        assert!(!valid_token(&valid[..42]));
        for byte in 0u8..=127u8 {
            let ch = byte as char;
            let candidate = format!("{}{}", &valid[..42], ch);
            let decoded = URL_SAFE_NO_PAD.decode_slice(&candidate, &mut [0u8; 32]) == Ok(32);
            assert_eq!(valid_token(&candidate), decoded, "last char byte={byte}");
        }
    }

    #[test]
    fn only_a_single_canonical_session_cookie_is_accepted() {
        let token = URL_SAFE_NO_PAD.encode([7; 32]);
        let mut headers = HeaderMap::new();
        headers.append(header::COOKIE, HeaderValue::from_static("other=value"));
        assert!(matches!(session_cookie(&headers), SessionCookie::Missing));
        let cookie = HeaderValue::from_str(&format!("{HOST_SESSION_COOKIE}={token}")).unwrap();
        headers.append(header::COOKIE, cookie.clone());
        assert_eq!(session_token(&headers), Some(token.as_str()));
        headers.append(header::COOKIE, cookie);
        assert!(matches!(session_cookie(&headers), SessionCookie::Invalid));
        assert!(!valid_token(&format!("{}Z", &token[..42])));
    }

    #[test]
    fn authenticated_writes_require_origin_and_same_origin_fetch_site_for_cookie() {
        let token = URL_SAFE_NO_PAD.encode([7; 32]);
        let origin = HeaderValue::from_static("https://example.test");
        let mut headers = HeaderMap::new();
        headers.append(
            header::COOKIE,
            HeaderValue::from_str(&format!("{HOST_SESSION_COOKIE}={token}")).unwrap(),
        );
        assert_eq!(
            authenticated_token(&headers, &origin, &Method::POST),
            Err(StatusCode::FORBIDDEN)
        );
        headers.insert(header::ORIGIN, origin.clone());
        assert_eq!(
            authenticated_token(&headers, &origin, &Method::POST),
            Ok(token.as_str())
        );
        headers.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert_eq!(
            authenticated_token(&headers, &origin, &Method::POST),
            Err(StatusCode::FORBIDDEN)
        );
        headers.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        assert_eq!(
            authenticated_token(&headers, &origin, &Method::POST),
            Ok(token.as_str())
        );
        headers.remove(header::ORIGIN);
        let bearer = URL_SAFE_NO_PAD.encode([9; 32]);
        let authorization = HeaderValue::from_str(&format!("Bearer {bearer}")).unwrap();
        headers.append(header::AUTHORIZATION, authorization.clone());
        assert_eq!(
            authenticated_token(&headers, &origin, &Method::POST),
            Ok(bearer.as_str())
        );
        headers.append(header::AUTHORIZATION, authorization);
        assert_eq!(
            authenticated_token(&headers, &origin, &Method::POST),
            Err(StatusCode::UNAUTHORIZED)
        );
    }

    #[test]
    fn session_cookie_is_host_scoped_by_default_and_supports_opt_in_lan_mode() {
        let token = URL_SAFE_NO_PAD.encode([9; 32]);
        let mut response = StatusCode::NO_CONTENT.into_response();
        set_session_cookie(&mut response, Some(&token));
        assert_eq!(
            response.headers()[header::SET_COOKIE],
            format!("{HOST_SESSION_COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Lax")
        );
        set_session_cookie(&mut response, None);
        assert_eq!(
            response.headers()[header::SET_COOKIE],
            format!("{HOST_SESSION_COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0")
        );

        let mut lan_response = StatusCode::NO_CONTENT.into_response();
        set_session_cookie_with_mode(&mut lan_response, Some(&token), CookieMode::LanInsecure);
        assert_eq!(
            lan_response.headers()[header::SET_COOKIE],
            format!("{LAN_SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax")
        );
    }

    #[test]
    fn session_cache_evicts_on_invalidate() {
        let cache = SessionCache::new(Duration::from_secs(5));
        let token = URL_SAFE_NO_PAD.encode([3; 32]);
        let hash = codenexus_core::identity::hash_password("cache-test-password").unwrap();
        let principal = codenexus_core::identity::login(
            &codenexus_core::identity::AccountRecord {
                id: "alice",
                enabled: true,
                role: "student",
                password_hash: &hash,
            },
            "cache-test-password",
        )
        .unwrap();
        cache.insert(&token, &principal);
        assert_eq!(cache.get(&token), Some(principal));
        cache.invalidate(&token);
        assert_eq!(cache.get(&token), None);
    }
}
