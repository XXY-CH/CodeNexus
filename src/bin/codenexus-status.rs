//! HTTP/1.1 endpoint for authenticated owner status polling behind a TLS proxy.
use std::{convert::Infallible, env, net::SocketAddr, sync::Arc, time::Duration};

use bytes::Bytes;
use codenexus_core::runtime::{
    poll::{PollConfig, PollDispatcher, PollOutcome},
    Result,
};
use http_body_util::Full;
use hyper::{
    body::Incoming, header, server::conn::http1, service::service_fn, Method, Request, Response,
    StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use percent_encoding::percent_decode_str;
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

async fn route(request: Request<Incoming>, pool: &PollDispatcher) -> Response<Full<Bytes>> {
    let empty = |status| reply(status, Bytes::new());
    if request.method() != Method::GET {
        return empty(StatusCode::METHOD_NOT_ALLOWED);
    }
    let path = request.uri().path();
    if path == "/healthz" {
        return reply(StatusCode::OK, Bytes::from_static(b"{}"));
    }
    let Some(segment) = path
        .strip_prefix("/v2/submissions/")
        .and_then(|s| s.strip_suffix("/status"))
    else {
        return empty(StatusCode::NOT_FOUND);
    };
    if segment.is_empty() || segment.len() > 4096 || segment.contains('/') {
        return empty(StatusCode::BAD_REQUEST);
    }
    let Ok(id) = percent_decode_str(segment).decode_utf8() else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if id.contains('\0') {
        return empty(StatusCode::BAD_REQUEST);
    }
    let Some(token) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    else {
        return empty(StatusCode::UNAUTHORIZED);
    };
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

#[tokio::main]
async fn main() -> Result<()> {
    let config = PollConfig {
        workers: setting("CODENEXUS_POLL_WORKERS", 4)?,
        batch_size: setting("CODENEXUS_POLL_BATCH", 256)?,
        queue_capacity: setting("CODENEXUS_POLL_QUEUE", 40000)?,
        ..PollConfig::default()
    };
    let url = env::var("CODENEXUS_DATABASE_URL")?;
    let pool =
        Arc::new(tokio::task::spawn_blocking(move || PollDispatcher::new(&url, config)).await??);
    let limit = setting("CODENEXUS_STATUS_CONNECTIONS", 40000)?;
    if !(1..=100_000).contains(&limit) {
        return Err("invalid connection limit".into());
    }
    let slots = Arc::new(Semaphore::new(limit));
    let addresses = env::var("CODENEXUS_STATUS_BIND").unwrap_or_else(|_| "127.0.0.1:8081".into());
    let mut listeners = JoinSet::new();
    for address in addresses.split(',') {
        let listener = TcpListener::bind(address.trim().parse::<SocketAddr>()?).await?;
        let pool = Arc::clone(&pool);
        let slots = Arc::clone(&slots);
        listeners.spawn(async move {
            loop {
                let (stream, _) = listener.accept().await?;
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                stream.set_nodelay(true)?;
                let pool = Arc::clone(&pool);
                tokio::spawn(async move {
                    let _permit = permit;
                    let service = service_fn(|request| async {
                        Ok::<_, Infallible>(route(request, &pool).await)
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
