//! Fail-open Redis shared cache for multi-gateway coherence.
//!
//! Every operation enforces a strict 50ms timeout and silently degrades on Redis
//! failure so gateway availability (A3) never depends on Redis being online.

use std::{sync::Arc, time::Duration};

use redis::{aio::MultiplexedConnection, Client};
use serde::{de::DeserializeOwned, Serialize};
use tokio::{sync::Mutex, time::timeout};

use crate::{redact_redis_url, validate_redis_url, Result};

const CACHE_OP_TIMEOUT: Duration = Duration::from_millis(50);
const CONNECT_OP_TIMEOUT: Duration = Duration::from_millis(150);
const EPOCH_TTL_SECS: u64 = 86_400;

#[derive(Clone)]
pub struct SharedCache {
    inner: Option<Arc<RedisCacheInner>>,
}

struct RedisCacheInner {
    client: Client,
    conn: Mutex<Option<MultiplexedConnection>>,
}

impl SharedCache {
    pub fn disabled() -> Self {
        Self { inner: None }
    }

    pub fn from_url(url: &str) -> Result<Self> {
        validate_redis_url(url)?;
        let client = Client::open(url).map_err(|err| redact_redis_url(&err.to_string()))?;
        Ok(Self {
            inner: Some(Arc::new(RedisCacheInner {
                client,
                conn: Mutex::new(None),
            })),
        })
    }

    pub fn from_env() -> Result<Self> {
        match std::env::var("CODENEXUS_REDIS_URL") {
            Ok(url) if !url.trim().is_empty() => Self::from_url(url.trim()),
            _ => Ok(Self::disabled()),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.is_some()
    }

    async fn connection(&self) -> Option<MultiplexedConnection> {
        let inner = self.inner.as_ref()?;
        let mut guard = inner.conn.lock().await;
        if let Some(conn) = guard.as_ref() {
            return Some(conn.clone());
        }
        match timeout(
            CONNECT_OP_TIMEOUT,
            inner.client.get_multiplexed_async_connection(),
        )
        .await
        {
            Ok(Ok(conn)) => {
                *guard = Some(conn.clone());
                Some(conn)
            }
            _ => None,
        }
    }

    async fn reset_connection(&self) {
        if let Some(inner) = self.inner.as_ref() {
            let mut guard = inner.conn.lock().await;
            *guard = None;
        }
    }

    pub async fn get_json<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let mut conn = self.connection().await?;
        let res = timeout(
            CACHE_OP_TIMEOUT,
            redis::cmd("GET")
                .arg(key)
                .query_async::<Option<String>>(&mut conn),
        )
        .await;
        match res {
            Ok(Ok(Some(raw))) => serde_json::from_str(&raw).ok(),
            Ok(Ok(None)) => None,
            _ => {
                self.reset_connection().await;
                None
            }
        }
    }

    pub async fn set_json<T: Serialize>(&self, key: &str, value: &T, ttl: Duration) {
        let Ok(raw) = serde_json::to_string(value) else {
            return;
        };
        let ttl_ms = ttl.as_millis().max(100) as u64;
        let Some(mut conn) = self.connection().await else {
            return;
        };
        let res = timeout(
            CACHE_OP_TIMEOUT,
            redis::cmd("SET")
                .arg(key)
                .arg(raw)
                .arg("PX")
                .arg(ttl_ms)
                .query_async::<()>(&mut conn),
        )
        .await;
        if !matches!(res, Ok(Ok(()))) {
            self.reset_connection().await;
        }
    }

    pub async fn delete(&self, key: &str) {
        let Some(mut conn) = self.connection().await else {
            return;
        };
        let res = timeout(
            CACHE_OP_TIMEOUT,
            redis::cmd("DEL").arg(key).query_async::<u64>(&mut conn),
        )
        .await;
        if !matches!(res, Ok(Ok(_))) {
            self.reset_connection().await;
        }
    }

    pub async fn bump_epoch(&self, key: &str) -> Option<u64> {
        let mut conn = self.connection().await?;
        let res = timeout(
            CACHE_OP_TIMEOUT,
            redis::cmd("INCR").arg(key).query_async::<u64>(&mut conn),
        )
        .await;
        match res {
            Ok(Ok(val)) => {
                let _ = timeout(
                    CACHE_OP_TIMEOUT,
                    redis::cmd("EXPIRE")
                        .arg(key)
                        .arg(EPOCH_TTL_SECS)
                        .query_async::<()>(&mut conn),
                )
                .await;
                Some(val)
            }
            _ => {
                self.reset_connection().await;
                None
            }
        }
    }

    pub async fn get_epoch(&self, key: &str) -> Option<u64> {
        let mut conn = self.connection().await?;
        let res = timeout(
            CACHE_OP_TIMEOUT,
            redis::cmd("GET")
                .arg(key)
                .query_async::<Option<u64>>(&mut conn),
        )
        .await;
        match res {
            Ok(Ok(val)) => val,
            _ => {
                self.reset_connection().await;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn disabled_cache_is_safe_noop() {
        let cache = SharedCache::disabled();
        assert!(!cache.is_enabled());
        cache
            .set_json(
                "k",
                &serde_json::json!({"ok": true}),
                Duration::from_secs(5),
            )
            .await;
        let got: Option<serde_json::Value> = cache.get_json("k").await;
        assert_eq!(got, None);
        assert_eq!(cache.bump_epoch("e").await, None);
    }

    #[tokio::test]
    async fn unreachable_redis_fails_open_within_timeout() {
        let cache = SharedCache::from_url("redis://127.0.0.1:1/0").unwrap();
        assert!(cache.is_enabled());
        let start = std::time::Instant::now();
        let got: Option<serde_json::Value> = cache.get_json("k").await;
        assert_eq!(got, None);
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
