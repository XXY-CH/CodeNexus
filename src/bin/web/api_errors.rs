use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;

use axum::{
    extract::Request,
    http::{header, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use rand_core::{OsRng, RngCore};
use serde_json::json;

static INSTANCE: LazyLock<u64> = LazyLock::new(|| OsRng.next_u64());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub(super) struct ErrorCode(pub(super) &'static str);

/// Keep the v1-compatible proxy responses intact and give new handlers one error contract.
pub(super) async fn format_response(request: Request, next: Next) -> Response {
    formatted(next.run(request).await)
}

pub(super) fn formatted(mut response: Response) -> Response {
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
