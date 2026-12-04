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
#[path = "status/practice.rs"]
mod practice;
use admission::{Admission, IpAdmission};
use bytes::Bytes;
use codenexus_core::runtime::{
    poll::{PollConfig, PollDispatcher, PollOutcome},
    Result,
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::Incoming, header, server::conn::http1, service::service_fn, Method, Request, Response,
    StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use percent_encoding::percent_decode_str;
use practice::{Action, PracticeService};
use tokio::{net::TcpListener, sync::Semaphore, task::JoinSet};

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
    res
}

async fn route(
    request: Request<Incoming>,
    pool: &PollDispatcher,
    personal: &PracticeService,
    uploads: &Semaphore,
    auth: &IpAdmission,
    auth_uploads: &Semaphore,
    peer: IpAddr,
) -> Response<Full<Bytes>> {
    let empty = |status| reply(status, Bytes::new());
    let path = request.uri().path();
    let bearer = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));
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
            (false, Some(token)) if token.len() == 43 => token.to_owned(),
            _ => return empty(StatusCode::UNAUTHORIZED),
        };
        let permit = if credentials {
            match auth.admit(peer) {
                Admission::Allowed => {}
                Admission::RateLimited(seconds) => {
                    let mut response = empty(StatusCode::TOO_MANY_REQUESTS);
                    response
                        .headers_mut()
                        .insert(header::RETRY_AFTER, header::HeaderValue::from(seconds));
                    return response;
                }
                Admission::AtCapacity => return empty(StatusCode::SERVICE_UNAVAILABLE),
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
            Ok(Err(_)) => return empty(StatusCode::PAYLOAD_TOO_LARGE),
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
        let (code, body) = personal.dispatch(&token, read).await;
        return reply(code, body);
    }
    if request.method() != Method::GET {
        return empty(StatusCode::METHOD_NOT_ALLOWED);
    }
    if path == "/healthz" {
        return reply(StatusCode::OK, Bytes::from_static(b"{}"));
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
            let Ok(id) = percent_decode_str(raw).decode_utf8() else {
                return empty(StatusCode::BAD_REQUEST);
            };
            if raw.contains('/')
                || id.is_empty()
                || id.contains('\0')
                || request.uri().query().is_some()
            {
                return empty(StatusCode::BAD_REQUEST);
            }
            Some(Action::Problem(id.into_owned()))
        }
        _ => None,
    };
    if let Some(read) = read {
        let token = match bearer {
            Some(token) if token.len() == 43 => token,
            None if !request.headers().contains_key(header::AUTHORIZATION) => "",
            _ => return empty(StatusCode::UNAUTHORIZED),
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
    if segment.is_empty() || segment.len() > 4096 || segment.contains('/') {
        return empty(StatusCode::BAD_REQUEST);
    }
    let Ok(id) = percent_decode_str(segment).decode_utf8() else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if id.contains('\0') {
        return empty(StatusCode::BAD_REQUEST);
    }
    let Some(token) = bearer else {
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

fn setting(name: &str, default: usize) -> Result<usize> {
    match env::var(name) {
        Ok(value) => Ok(value.parse()?),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(error.into()),
    }
}

fn auth_setting(name: &str, default: usize, max: usize) -> Result<usize> {
    let value = setting(name, default)?;
    if !(1..=max).contains(&value) {
        return Err(format!("{name} must be between 1 and {max}").into());
    }
    Ok(value)
}

#[tokio::main]
async fn main() -> Result<()> {
    let config = PollConfig {
        workers: setting("CODENEXUS_POLL_WORKERS", 4)?,
        batch_size: setting("CODENEXUS_POLL_BATCH", 256)?,
        queue_capacity: setting("CODENEXUS_POLL_QUEUE", 40000)?,
        ..PollConfig::default()
    };
    let url = env::var("CODENEXUS_DATABASE_URL")?;
    let personal = PracticeService::new(
        &url,
        auth_setting("CODENEXUS_AUTH_WORKERS", 2, 32)?,
        auth_setting("CODENEXUS_AUTH_QUEUE", 64, 4096)?,
    )?;
    let auth = Arc::new(IpAdmission::new(
        auth_setting("CODENEXUS_AUTH_RATE", 16, 10_000)?,
        auth_setting("CODENEXUS_AUTH_BURST", 64, 100_000)?,
        auth_setting("CODENEXUS_AUTH_PEERS", 16_384, 100_000)?,
    ));
    let auth_uploads = Arc::new(Semaphore::new(auth_setting(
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
    let addresses = env::var("CODENEXUS_STATUS_BIND").unwrap_or_else(|_| "127.0.0.1:8081".into());
    let mut listeners = JoinSet::new();
    for address in addresses.split(',') {
        let listener = TcpListener::bind(address.trim().parse::<SocketAddr>()?).await?;
        let pool = Arc::clone(&pool);
        let slots = Arc::clone(&slots);
        let personal = personal.clone();
        let uploads = uploads.clone();
        let auth = auth.clone();
        let auth_uploads = auth_uploads.clone();
        listeners.spawn(async move {
            loop {
                let (stream, peer) = listener.accept().await?;
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                stream.set_nodelay(true)?;
                let pool = Arc::clone(&pool);
                let personal = personal.clone();
                let uploads = uploads.clone();
                let auth = auth.clone();
                let auth_uploads = auth_uploads.clone();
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
    listeners.join_next().await.ok_or("no listeners")???;
    Ok(())
}
