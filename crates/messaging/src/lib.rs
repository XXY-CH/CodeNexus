//! Redis Streams event bus and fail-open shared multi-gateway cache.
//!
//! Designed around CodeNexus's A3 availability invariant:
//! - Producers write atomically to their own PostgreSQL transactional outbox.
//! - Relays publish outbox rows to Redis Streams (`XADD`) and recover cleanly
//!   across Redis outages with zero lost events.
//! - Consumers process streams via Redis Consumer Groups (`XREADGROUP` /
//!   `XAUTOCLAIM` / `XACK`) paired with local PostgreSQL idempotency tables.
//! - Multi-gateway caches (`SharedCache`) enforce strict timeouts (50ms) and
//!   silently fall back to local memory / Core PostgreSQL when Redis is down.

pub mod cache;
pub mod streams;

pub use cache::SharedCache;
pub use streams::{StreamBus, StreamEntry, StreamStats};

use std::error::Error;
use url::Url;

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// Validate a Redis connection URL (`redis://` or `rediss://`) without leaking credentials.
pub fn validate_redis_url(raw: &str) -> Result<()> {
    if raw.trim().is_empty() || raw.bytes().any(|b| b.is_ascii_control()) {
        return Err("CODENEXUS_REDIS_URL must be a non-empty Redis URL".into());
    }
    let parsed = Url::parse(raw).map_err(|_| "CODENEXUS_REDIS_URL is not a valid URL")?;
    if !matches!(parsed.scheme(), "redis" | "rediss") {
        return Err("CODENEXUS_REDIS_URL must use redis:// or rediss:// scheme".into());
    }
    if parsed.host_str().is_none() {
        return Err("CODENEXUS_REDIS_URL must specify a host".into());
    }
    Ok(())
}

/// Redact password credentials from any `redis://` or `rediss://` URL in logs or errors.
pub fn redact_redis_url(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest
        .find("redis://")
        .into_iter()
        .chain(rest.find("rediss://"))
        .min()
    {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | ')' | ','))
            .unwrap_or(tail.len());
        let candidate = &tail[..end];
        if let Ok(mut parsed) = Url::parse(candidate) {
            if parsed.password().is_some() {
                let _ = parsed.set_password(Some("REDACTED"));
            }
            out.push_str(parsed.as_str());
        } else {
            out.push_str("redis://REDACTED");
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_redacts_redis_urls() {
        assert!(validate_redis_url("redis://127.0.0.1:6379/0").is_ok());
        assert!(validate_redis_url("rediss://:s3cr3t@redis.internal:6380/0").is_ok());
        assert!(validate_redis_url("http://127.0.0.1:6379").is_err());
        assert!(validate_redis_url("").is_err());

        let redacted =
            redact_redis_url("failed connecting to redis://:supersecret@127.0.0.1:6379/0 now");
        assert!(!redacted.contains("supersecret"), "{redacted}");
        assert!(redacted.contains("REDACTED"), "{redacted}");
    }
}
