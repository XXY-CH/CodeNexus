//! HTTP/1.1 practice and owner status API behind a TLS proxy.
use std::{
    convert::Infallible,
    env,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

#[path = "shared/admission.rs"]
mod admission;
#[path = "status/login_admission.rs"]
mod login_admission;
#[path = "status/practice.rs"]
mod practice;
use admission::{Admission, IpAdmission};
use bytes::Bytes;
use codenexus_core::{
    identity::ct_eq,
    runtime::{
        poll::{PollConfig, PollDispatcher, PollOutcome},
        Result,
    },
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::Incoming, header, server::conn::http1, service::service_fn, HeaderMap, Method, Request,
    Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use percent_encoding::percent_decode_str;
use practice::{Action, PracticeService};
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, sync::Semaphore, task::JoinSet};

const INTERNAL_AUTH_HEADER: &str = "x-codenexus-internal-auth";
const INTERNAL_CLIENT_IP_HEADER: &str = "x-codenexus-internal-client-ip";

#[inline]
fn valid_token(token: &str) -> bool {
    codenexus_core::api_keys::is_valid_bearer_token(token)
}

#[derive(Debug, Eq, PartialEq)]
enum BearerHeader<'a> {
    Missing,
    Invalid,
    Valid(&'a str),
}

fn extract_bearer(headers: &HeaderMap) -> BearerHeader<'_> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let Some(first) = values.next() else {
        return BearerHeader::Missing;
    };
    if values.next().is_some() {
        return BearerHeader::Invalid;
    }
    match first
        .to_str()
        .ok()
        .and_then(|value| value.strip_prefix("Bearer "))
    {
        Some(token) if valid_token(token) => BearerHeader::Valid(token),
        _ => BearerHeader::Invalid,
    }
}

fn verify_internal_auth(headers: &HeaderMap, expected_digest: Option<&[u8; 32]>) -> bool {
    let Some(expected) = expected_digest else {
        return true;
    };
    let mut values = headers.get_all(INTERNAL_AUTH_HEADER).iter();
    let Some(first) = values.next() else {
        return false;
    };
    if values.next().is_some() {
        return false;
    }
    let actual: [u8; 32] = Sha256::digest(first.as_bytes()).into();
    ct_eq(&actual, expected)
}

fn valid_escapes(value: &str) -> bool {
    value.bytes().enumerate().all(|(index, byte)| {
        byte != b'%'
            || value
                .as_bytes()
                .get(index + 1..index + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

fn reply(status: StatusCode, body: Bytes) -> Response<Full<Bytes>> {
    let mut res = Response::new(Full::new(body));
    *res.status_mut() = status;
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    res.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    res
}

struct AuthAdmission {
    peers: IpAdmission,
    accounts: login_admission::LoginAdmission,
}

fn rejection(admission: Admission) -> Option<Response<Full<Bytes>>> {
    match admission {
        Admission::Allowed => None,
        Admission::RateLimited(seconds) => {
            let mut response = reply(StatusCode::TOO_MANY_REQUESTS, Bytes::new());
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, header::HeaderValue::from(seconds));
            Some(response)
        }
        Admission::AtCapacity => Some(reply(StatusCode::SERVICE_UNAVAILABLE, Bytes::new())),
    }
}

#[allow(clippy::too_many_arguments)]
async fn route(
    request: Request<Incoming>,
    pool: &PollDispatcher,
    personal: &PracticeService,
    uploads: &Semaphore,
    auth: &AuthAdmission,
    auth_uploads: &Semaphore,
    internal_auth: Option<&[u8; 32]>,
    peer: IpAddr,
) -> Response<Full<Bytes>> {
    let empty = |status| reply(status, Bytes::new());
    let path = request.uri().path();
    if request.method() == Method::GET && path == "/healthz" {
        return reply(StatusCode::OK, Bytes::from_static(b"{}"));
    }
    if !verify_internal_auth(request.headers(), internal_auth) {
        return empty(StatusCode::UNAUTHORIZED);
    }
    let bearer = extract_bearer(request.headers());
    if request.method() == Method::POST
        && matches!(
            path,
            "/v2/sessions" | "/v2/students" | "/v2/practice/submissions"
        )
    {
        if request.uri().query().is_some() {
            return empty(StatusCode::BAD_REQUEST);
        }
        let register = path == "/v2/students";
        let credentials = register || path == "/v2/sessions";
        let token = match (credentials, bearer) {
            (true, _) => String::new(),
            (false, BearerHeader::Valid(token)) => token.to_owned(),
            _ => return empty(StatusCode::UNAUTHORIZED),
        };
        let permit = if credentials {
            let client_ip = if internal_auth.is_some() {
                // This header is read only after verifying the internal credential.
                let mut values = request.headers().get_all(INTERNAL_CLIENT_IP_HEADER).iter();
                if let Some(value) = values.next() {
                    match value
                        .to_str()
                        .ok()
                        .and_then(|value| value.parse::<IpAddr>().ok())
                    {
                        Some(ip) if values.next().is_none() => ip.to_canonical(),
                        _ => return empty(StatusCode::BAD_REQUEST),
                    }
                } else {
                    peer
                }
            } else {
                peer
            };
            if let Some(response) = rejection(auth.peers.admit(client_ip)) {
                return response;
            }
            let Ok(permit) = auth_uploads.try_acquire() else {
                return empty(StatusCode::SERVICE_UNAVAILABLE);
            };
            permit
        } else {
            let Ok(Ok(permit)) =
                tokio::time::timeout(Duration::from_secs(2), uploads.acquire()).await
            else {
                return empty(StatusCode::SERVICE_UNAVAILABLE);
            };
            permit
        };
        let max_bytes = if credentials { 8192 } else { 400 * 1024 };
        let body = match tokio::time::timeout(
            Duration::from_secs(10),
            Limited::new(request.into_body(), max_bytes).collect(),
        )
        .await
        {
            Ok(Ok(body)) => body.to_bytes(),
            Ok(Err(error)) if error.is::<http_body_util::LengthLimitError>() => {
                return empty(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Ok(Err(_)) => return empty(StatusCode::BAD_REQUEST),
            Err(_) => return empty(StatusCode::REQUEST_TIMEOUT),
        };
        let read = if register {
            serde_json::from_slice(&body).map(Action::Register)
        } else if credentials {
            serde_json::from_slice(&body).map(Action::Login)
        } else {
            serde_json::from_slice(&body).map(Action::Submit)
        };
        drop(body);
        drop(permit);
        let Ok(read) = read else {
            return empty(StatusCode::BAD_REQUEST);
        };
        // Match login_session's exact ID comparison before any account lookup.
        let login_key = if let Action::Login(input) = &read {
            let key = Sha256::digest(input.id.as_bytes()).into();
            if let Some(response) = rejection(auth.accounts.admit(key)) {
                return response;
            }
            Some(key)
        } else {
            None
        };
        let (code, body) = personal.dispatch(&token, read).await;
        if let (Some(key), StatusCode::CONFLICT) = (login_key, code) {
            auth.accounts.refund_challenge(key);
        }
        return reply(code, body);
    }
    if request.method() != Method::GET {
        return empty(StatusCode::METHOD_NOT_ALLOWED);
    }
    let read = match path {
        "/v2/judge/languages" if request.uri().query().is_none() => Some(Action::Languages),
        "/v2/judge/languages" => return empty(StatusCode::BAD_REQUEST),
        "/v2/me/profile" if request.uri().query().is_none() => Some(Action::Profile),
        "/v2/me/profile" => return empty(StatusCode::BAD_REQUEST),
        "/v2/me/submissions" => match Action::history_query(request.uri().query()) {
            Some(read) => Some(read),
            None => return empty(StatusCode::BAD_REQUEST),
        },
        "/v2/problems" => match Action::catalog_query(request.uri().query()) {
            Some(read) => Some(read),
            None => return empty(StatusCode::BAD_REQUEST),
        },
        _ if path.starts_with("/v2/problems/") => {
            let raw = &path["/v2/problems/".len()..];
            if raw.is_empty()
                || raw.len() > 4096
                || raw.contains('/')
                || !valid_escapes(raw)
                || request.uri().query().is_some()
            {
                return empty(StatusCode::BAD_REQUEST);
            }
            let Ok(id) = percent_decode_str(raw).decode_utf8() else {
                return empty(StatusCode::BAD_REQUEST);
            };
            if id.is_empty() || id.contains('\0') {
                return empty(StatusCode::BAD_REQUEST);
            }
            Some(Action::Problem(id.into_owned()))
        }
        _ => None,
    };
    if let Some(read) = read {
        let token = match bearer {
            BearerHeader::Valid(token) => token,
            BearerHeader::Missing => "",
            BearerHeader::Invalid => return empty(StatusCode::UNAUTHORIZED),
        };
        let (code, body) = personal.dispatch(token, read).await;
        return reply(code, body);
    }
    let Some((segment, resource)) = path
        .strip_prefix("/v2/submissions/")
        .and_then(|s| s.rsplit_once('/'))
    else {
        return empty(StatusCode::NOT_FOUND);
    };
    if !matches!(resource, "status" | "details") {
        return empty(StatusCode::NOT_FOUND);
    }
    if segment.is_empty()
        || segment.len() > 4096
        || segment.contains('/')
        || !valid_escapes(segment)
    {
        return empty(StatusCode::BAD_REQUEST);
    }
    let Ok(id) = percent_decode_str(segment).decode_utf8() else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if id.contains('\0') {
        return empty(StatusCode::BAD_REQUEST);
    }
    let BearerHeader::Valid(token) = bearer else {
        return empty(StatusCode::UNAUTHORIZED);
    };
    if resource == "details" {
        if request.uri().query().is_some() {
            return empty(StatusCode::BAD_REQUEST);
        }
        let (code, body) = personal
            .dispatch(token, Action::JudgeDetails(id.into_owned()))
            .await;
        return reply(code, body);
    }
    let Ok(pending) = pool.submit(token, &id) else {
        return empty(StatusCode::SERVICE_UNAVAILABLE);
    };
    match tokio::time::timeout(Duration::from_secs(30), pending).await {
        Ok(Ok(Ok(PollOutcome::Unauthorized))) => empty(StatusCode::UNAUTHORIZED),
        Ok(Ok(Ok(PollOutcome::NotFound))) => empty(StatusCode::NOT_FOUND),
        Ok(Ok(Ok(PollOutcome::Found(status)))) => match serde_json::to_vec(&status) {
            Ok(body) => reply(StatusCode::OK, body.into()),
            Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
        },
        _ => empty(StatusCode::SERVICE_UNAVAILABLE),
    }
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

fn setting(name: &str, default: usize) -> Result<usize> {
    match env::var(name) {
        Ok(value) => Ok(value.parse()?),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(error.into()),
    }
}

fn bounded_setting(name: &str, default: usize, max: usize) -> Result<usize> {
    let value = setting(name, default)?;
    if !(1..=max).contains(&value) {
        return Err(format!("{name} must be between 1 and {max}").into());
    }
    Ok(value)
}

fn parse_bind_addresses(
    raw: &str,
    allow_non_loopback: bool,
    has_internal_auth: bool,
) -> Result<Vec<SocketAddr>> {
    let mut parsed = Vec::new();
    for address in raw.split(',') {
        let addr: SocketAddr = address.trim().parse()?;
        if !addr.ip().is_loopback() {
            if !allow_non_loopback {
                return Err(
                    "CODENEXUS_STATUS_BIND must be loopback unless CODENEXUS_STATUS_ALLOW_NON_LOOPBACK=1"
                        .into(),
                );
            }
            if !has_internal_auth {
                return Err(
                    "non-loopback CODENEXUS_STATUS_BIND requires CODENEXUS_INTERNAL_AUTH_TOKEN"
                        .into(),
                );
            }
        }
        parsed.push(addr);
    }
    if parsed.is_empty() {
        return Err("CODENEXUS_STATUS_BIND must not be empty".into());
    }
    Ok(parsed)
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

    let internal_auth: Option<Arc<[u8; 32]>> = optional_setting("CODENEXUS_INTERNAL_AUTH_TOKEN")?
        .filter(|value| !value.is_empty())
        .map(|token| {
            if !(32..=256).contains(&token.len())
                || !token.bytes().all(|byte| byte.is_ascii_graphic())
            {
                return Err(
                    "CODENEXUS_INTERNAL_AUTH_TOKEN must contain 32 to 256 visible ASCII characters"
                        .into(),
                );
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Arc::new(
                Sha256::digest(token.as_bytes()).into(),
            ))
        })
        .transpose()?;
    let allow_non_loopback = bool_setting("CODENEXUS_STATUS_ALLOW_NON_LOOPBACK")?;
    let addresses =
        optional_setting("CODENEXUS_STATUS_BIND")?.unwrap_or_else(|| "127.0.0.1:8081".into());
    let bind_addrs = parse_bind_addresses(&addresses, allow_non_loopback, internal_auth.is_some())?;
    let config = PollConfig {
        workers: setting("CODENEXUS_POLL_WORKERS", 4)?,
        batch_size: setting("CODENEXUS_POLL_BATCH", 256)?,
        queue_capacity: setting("CODENEXUS_POLL_QUEUE", 40000)?,
        ..PollConfig::default()
    };
    let url = env::var("CODENEXUS_DATABASE_URL")?;
    let personal = PracticeService::new(
        &url,
        bounded_setting("CODENEXUS_PRACTICE_WORKERS", 4, 32)?,
        bounded_setting("CODENEXUS_PRACTICE_QUEUE", 512, 4096)?,
        bounded_setting("CODENEXUS_AUTH_WORKERS", 2, 32)?,
        bounded_setting("CODENEXUS_AUTH_QUEUE", 64, 4096)?,
    )?;
    let auth = Arc::new(AuthAdmission {
        peers: IpAdmission::new(
            bounded_setting("CODENEXUS_AUTH_RATE", 16, 10_000)?,
            bounded_setting("CODENEXUS_AUTH_BURST", 64, 100_000)?,
            bounded_setting("CODENEXUS_AUTH_PEERS", 16_384, 100_000)?,
        ),
        accounts: login_admission::LoginAdmission::default(),
    });
    let auth_uploads = Arc::new(Semaphore::new(bounded_setting(
        "CODENEXUS_AUTH_UPLOADS",
        16,
        4096,
    )?));
    let pool =
        Arc::new(tokio::task::spawn_blocking(move || PollDispatcher::new(&url, config)).await??);
    let limit = setting("CODENEXUS_STATUS_CONNECTIONS", 40000)?;
    if !(1..=100_000).contains(&limit) {
        return Err("invalid connection limit".into());
    }
    let slots = Arc::new(Semaphore::new(limit));
    let uploads = Arc::new(Semaphore::new(64));
    let mut listeners = JoinSet::new();
    for address in bind_addrs {
        let listener = TcpListener::bind(address).await?;
        let pool = Arc::clone(&pool);
        let slots = Arc::clone(&slots);
        let personal = personal.clone();
        let uploads = uploads.clone();
        let auth = auth.clone();
        let auth_uploads = auth_uploads.clone();
        let internal_auth = internal_auth.clone();
        listeners.spawn(async move {
            loop {
                let (stream, peer) = match listener.accept().await {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        if !matches!(
                            error.kind(),
                            std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::ConnectionAborted
                                | std::io::ErrorKind::Interrupted
                        ) {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        continue;
                    }
                };
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                if stream.set_nodelay(true).is_err() {
                    continue;
                }
                let pool = Arc::clone(&pool);
                let personal = personal.clone();
                let uploads = uploads.clone();
                let auth = auth.clone();
                let auth_uploads = auth_uploads.clone();
                let internal_auth = internal_auth.clone();
                let peer = peer.ip().to_canonical();
                tokio::spawn(async move {
                    let _permit = permit;
                    let service = service_fn(|request| async {
                        Ok::<_, Infallible>(
                            route(
                                request,
                                &pool,
                                &personal,
                                &uploads,
                                &auth,
                                &auth_uploads,
                                internal_auth.as_deref(),
                                peer,
                            )
                            .await,
                        )
                    });
                    let _ = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(60))
                        .max_buf_size(16384)
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
            #[allow(unreachable_code)]
            Ok::<(), std::io::Error>(())
        });
    }
    tokio::select! {
        _ = codenexus_core::runtime::shutdown_signal() => {
            listeners.abort_all();
        }
        res = listeners.join_next() => {
            if let Some(err) = res {
                err??;
            }
        }
    }
    pool.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use hyper::header::HeaderValue;

    #[test]
    fn extract_bearer_rejects_duplicates_and_non_canonical_tokens() {
        let token = URL_SAFE_NO_PAD.encode([11u8; 32]);
        let mut headers = HeaderMap::new();
        assert_eq!(extract_bearer(&headers), BearerHeader::Missing);

        let value = HeaderValue::from_str(&format!("Bearer {token}")).unwrap();
        headers.append(header::AUTHORIZATION, value.clone());
        assert_eq!(
            extract_bearer(&headers),
            BearerHeader::Valid(token.as_str())
        );

        headers.append(header::AUTHORIZATION, value);
        assert_eq!(extract_bearer(&headers), BearerHeader::Invalid);

        let mut bad = HeaderMap::new();
        bad.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {}Z", &token[..42])).unwrap(),
        );
        assert_eq!(extract_bearer(&bad), BearerHeader::Invalid);
    }

    #[test]
    fn verify_internal_auth_uses_constant_time_digest_and_rejects_duplicates() {
        let secret = "internal-shared-secret-token-0123456789";
        let digest: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
        let mut headers = HeaderMap::new();
        assert!(verify_internal_auth(&headers, None));
        assert!(!verify_internal_auth(&headers, Some(&digest)));

        headers.append(INTERNAL_AUTH_HEADER, HeaderValue::from_static(secret));
        assert!(verify_internal_auth(&headers, Some(&digest)));

        headers.append(INTERNAL_AUTH_HEADER, HeaderValue::from_static(secret));
        assert!(!verify_internal_auth(&headers, Some(&digest)));

        headers.insert(INTERNAL_AUTH_HEADER, HeaderValue::from_static("wrong"));
        assert!(!verify_internal_auth(&headers, Some(&digest)));
    }

    #[test]
    fn non_loopback_bind_requires_opt_in_and_internal_auth() {
        assert!(parse_bind_addresses("127.0.0.1:8081,[::1]:8082", false, false).is_ok());
        assert!(parse_bind_addresses("0.0.0.0:8081", false, true).is_err());
        assert!(parse_bind_addresses("127.0.0.1:8081,[::]:8082", true, false).is_err());
        assert!(parse_bind_addresses("0.0.0.0:8081", true, true).is_ok());
    }
}
