use std::{
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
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
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use codenexus_core::{
    identity::{Principal, Role},
    runtime::{store::Store, Result},
};
use serde::Deserialize;
use serde_json::json;
use tokio::{sync::oneshot, time::timeout};

use super::{same_origin, WebState};

const SESSION_COOKIE: &str = "__Host-codenexus_session";
const COOKIE_ATTRIBUTES: &str = "Path=/; Secure; HttpOnly; SameSite=Lax";

enum SessionCookie<'a> {
    Missing,
    Invalid,
    Token(&'a str),
}

fn valid_token(token: &str) -> bool {
    token.len() == 43 && URL_SAFE_NO_PAD.decode_slice(token, &mut [0; 32]) == Ok(32)
}

fn session_cookie(headers: &HeaderMap) -> SessionCookie<'_> {
    let mut result = SessionCookie::Missing;
    for pair in headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
    {
        let pair = pair.trim();
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if name.trim() == SESSION_COOKIE {
            if !matches!(result, SessionCookie::Missing) || !valid_token(value) {
                return SessionCookie::Invalid;
            }
            result = SessionCookie::Token(value);
        }
    }
    result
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

fn set_session_cookie(response: &mut Response, token: Option<&str>) {
    let value = match token {
        Some(token) => format!("{SESSION_COOKIE}={token}; {COOKIE_ATTRIBUTES}"),
        None => format!("{SESSION_COOKIE}=; {COOKIE_ATTRIBUTES}; Max-Age=0"),
    };
    let mut value = HeaderValue::from_str(&value).expect("validated session cookie");
    value.set_sensitive(true);
    response.headers_mut().insert(header::SET_COOKIE, value);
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

type Job = Box<dyn FnOnce(&mut Option<Store>, &str) + Send>;

#[derive(Clone)]
pub(super) struct BrowserService {
    jobs: mpsc::SyncSender<Job>,
}

impl BrowserService {
    pub(super) fn new(url: &str, workers: usize, queue: usize) -> Result<Self> {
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
                        let job = receive.lock().unwrap().recv();
                        let Ok(job) = job else { break };
                        job(&mut connection, &url);
                    }
                })?;
        }
        Ok(Self { jobs })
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
                if result.is_err() {
                    *connection = None;
                }
                let _ = reply.send(result);
            }))
            .map_err(|_| unavailable)?;
        match timeout(Duration::from_secs(30), result).await {
            Ok(Ok(Ok(principal))) => Ok(principal),
            _ => Err(unavailable),
        }
    }

    async fn dispatch_session(
        &self,
        token: &str,
        action: SessionAction,
    ) -> std::result::Result<Option<Principal>, StatusCode> {
        let token = token.to_owned();
        self.dispatch(move |store| action.execute(store, &token))
            .await
    }

    pub(super) async fn dispatch_authenticated<T: Send + 'static>(
        &self,
        token: &str,
        action: impl FnOnce(&mut Store, &Principal) -> Result<T> + Send + 'static,
    ) -> std::result::Result<T, StatusCode> {
        let token = token.to_owned();
        self.dispatch(move |store| {
            store
                .session_principal(&token)?
                .map(|principal| action(store, &principal))
                .transpose()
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
    let Ok(session) = serde_json::from_slice::<Session>(&body) else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    if !valid_token(&session.token) {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    set_session_cookie(&mut response, Some(&session.token));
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
    let mut response = state.proxy.forward(request).await;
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
    let entries: &[&str] = match principal.as_ref().map(Principal::role) {
        Some(Role::Teacher) => &["practice", "classroom", "authoring", "contests"],
        Some(Role::Student) => &["practice", "classroom", "contests"],
        None => &["practice"],
    };
    let viewer = principal.map(|viewer| {
        let role = match viewer.role() {
            Role::Student => "student",
            Role::Teacher => "teacher",
        };
        json!({"id": viewer.id(), "role": role})
    });
    let mut response = Json(json!({"viewer": viewer, "entries": entries})).into_response();
    if clear {
        set_session_cookie(&mut response, None);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_single_canonical_session_cookie_is_accepted() {
        let token = URL_SAFE_NO_PAD.encode([7; 32]);
        let mut headers = HeaderMap::new();
        headers.append(header::COOKIE, HeaderValue::from_static("other=value"));
        assert!(matches!(session_cookie(&headers), SessionCookie::Missing));
        let cookie = HeaderValue::from_str(&format!("{SESSION_COOKIE}={token}")).unwrap();
        headers.append(header::COOKIE, cookie.clone());
        assert_eq!(session_token(&headers), Some(token.as_str()));
        headers.append(header::COOKIE, cookie);
        assert!(matches!(session_cookie(&headers), SessionCookie::Invalid));
        assert!(!valid_token(&format!("{}Z", &token[..42])));
    }

    #[test]
    fn authenticated_writes_require_origin_for_cookie_and_reject_duplicate_bearer() {
        let token = URL_SAFE_NO_PAD.encode([7; 32]);
        let origin = HeaderValue::from_static("https://example.test");
        let mut headers = HeaderMap::new();
        headers.append(
            header::COOKIE,
            HeaderValue::from_str(&format!("{SESSION_COOKIE}={token}")).unwrap(),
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
    fn session_cookie_is_host_scoped_and_can_be_expired() {
        let token = URL_SAFE_NO_PAD.encode([9; 32]);
        let mut response = StatusCode::NO_CONTENT.into_response();
        set_session_cookie(&mut response, Some(&token));
        assert_eq!(
            response.headers()[header::SET_COOKIE],
            format!("{SESSION_COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Lax")
        );
        set_session_cookie(&mut response, None);
        assert_eq!(
            response.headers()[header::SET_COOKIE],
            format!("{SESSION_COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0")
        );
    }
}
