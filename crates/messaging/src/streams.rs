//! Synchronous Redis Streams client (`XADD`, `XGROUP CREATE`, `XREADGROUP`,
//! `XAUTOCLAIM`, `XACK`, `XLEN`, `XPENDING`) with resilient reconnect.

use std::time::Duration;

use redis::{Client, Connection, Value};

use crate::{redact_redis_url, validate_redis_url, Result};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const DEFAULT_RW_TIMEOUT: Duration = Duration::from_secs(5);
const STREAM_MAXLEN: usize = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub struct StreamEntry {
    pub stream_id: String,
    pub event_id: String,
    pub event_type: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamStats {
    pub stream: String,
    pub length: u64,
    pub pending: u64,
}

pub struct StreamBus {
    client: Client,
    conn: Option<Connection>,
}

impl StreamBus {
    pub fn connect(url: &str) -> Result<Self> {
        validate_redis_url(url)?;
        let client = Client::open(url).map_err(|err| redact_redis_url(&err.to_string()))?;
        let mut bus = Self { client, conn: None };
        bus.ensure_connected()?;
        Ok(bus)
    }

    /// Construct a lazy bus that connects on first command (never blocks startup if Redis is down).
    pub fn open_lazy(url: &str) -> Result<Self> {
        validate_redis_url(url)?;
        let client = Client::open(url).map_err(|err| redact_redis_url(&err.to_string()))?;
        Ok(Self { client, conn: None })
    }

    fn ensure_connected(&mut self) -> Result<&mut Connection> {
        if self.conn.is_none() {
            let conn = self
                .client
                .get_connection_with_timeout(CONNECT_TIMEOUT)
                .map_err(|err| redact_redis_url(&err.to_string()))?;
            conn.set_read_timeout(Some(DEFAULT_RW_TIMEOUT))?;
            conn.set_write_timeout(Some(DEFAULT_RW_TIMEOUT))?;
            self.conn = Some(conn);
        }
        Ok(self.conn.as_mut().expect("redis connection initialized"))
    }

    fn drop_connection(&mut self) {
        self.conn = None;
    }

    pub fn ping(&mut self) -> Result<()> {
        let res: redis::RedisResult<String> = {
            let conn = self.ensure_connected()?;
            redis::cmd("PING").query(conn)
        };
        if let Err(err) = res {
            self.drop_connection();
            return Err(redact_redis_url(&err.to_string()).into());
        }
        Ok(())
    }

    pub fn publish(
        &mut self,
        stream: &str,
        event_id: &str,
        event_type: &str,
        payload: &serde_json::Value,
    ) -> Result<String> {
        let payload_str = serde_json::to_string(payload)?;
        let res: redis::RedisResult<String> = {
            let conn = self.ensure_connected()?;
            redis::cmd("XADD")
                .arg(stream)
                .arg("MAXLEN")
                .arg("~")
                .arg(STREAM_MAXLEN)
                .arg("*")
                .arg("event_id")
                .arg(event_id)
                .arg("event_type")
                .arg(event_type)
                .arg("payload")
                .arg(&payload_str)
                .query(conn)
        };
        match res {
            Ok(stream_id) => Ok(stream_id),
            Err(err) => {
                self.drop_connection();
                Err(redact_redis_url(&err.to_string()).into())
            }
        }
    }

    /// Best-effort cache key invalidation over the active Redis connection.
    pub fn del_key(&mut self, key: &str) {
        if let Ok(conn) = self.ensure_connected() {
            let _: redis::RedisResult<i64> = redis::cmd("DEL").arg(key).query(conn);
        }
    }

    pub fn ensure_group(&mut self, stream: &str, group: &str) -> Result<()> {
        let res: redis::RedisResult<String> = {
            let conn = self.ensure_connected()?;
            redis::cmd("XGROUP")
                .arg("CREATE")
                .arg(stream)
                .arg(group)
                .arg("0")
                .arg("MKSTREAM")
                .query(conn)
        };
        match res {
            Ok(_) => Ok(()),
            Err(err) if err.to_string().contains("BUSYGROUP") => Ok(()),
            Err(err) => {
                self.drop_connection();
                Err(redact_redis_url(&err.to_string()).into())
            }
        }
    }

    pub fn read_group(
        &mut self,
        stream: &str,
        group: &str,
        consumer: &str,
        count: usize,
        block_ms: usize,
    ) -> Result<Vec<StreamEntry>> {
        let count = count.max(1);
        let res: redis::RedisResult<Value> = {
            let conn = self.ensure_connected()?;
            let timeout = Duration::from_millis((block_ms as u64).saturating_add(3000));
            let _ = conn.set_read_timeout(Some(timeout));
            let mut cmd = redis::cmd("XREADGROUP");
            cmd.arg("GROUP")
                .arg(group)
                .arg(consumer)
                .arg("COUNT")
                .arg(count);
            if block_ms > 0 {
                cmd.arg("BLOCK").arg(block_ms);
            }
            cmd.arg("STREAMS").arg(stream).arg(">").query(conn)
        };
        match res {
            Ok(value) => parse_xreadgroup_reply(value),
            Err(err) => {
                self.drop_connection();
                Err(redact_redis_url(&err.to_string()).into())
            }
        }
    }

    /// Reclaim idle pending messages from crashed consumers (`XAUTOCLAIM`).
    pub fn autoclaim(
        &mut self,
        stream: &str,
        group: &str,
        consumer: &str,
        min_idle_ms: u64,
        count: usize,
    ) -> Result<Vec<StreamEntry>> {
        let res: redis::RedisResult<Value> = {
            let conn = self.ensure_connected()?;
            redis::cmd("XAUTOCLAIM")
                .arg(stream)
                .arg(group)
                .arg(consumer)
                .arg(min_idle_ms)
                .arg("0-0")
                .arg("COUNT")
                .arg(count.max(1))
                .query(conn)
        };
        match res {
            Ok(value) => parse_xautoclaim_reply(value),
            Err(err) => {
                self.drop_connection();
                Err(redact_redis_url(&err.to_string()).into())
            }
        }
    }

    pub fn ack(&mut self, stream: &str, group: &str, ids: &[&str]) -> Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let res: redis::RedisResult<u64> = {
            let conn = self.ensure_connected()?;
            let mut cmd = redis::cmd("XACK");
            cmd.arg(stream).arg(group);
            for id in ids {
                cmd.arg(*id);
            }
            cmd.query(conn)
        };
        match res {
            Ok(acked) => Ok(acked),
            Err(err) => {
                self.drop_connection();
                Err(redact_redis_url(&err.to_string()).into())
            }
        }
    }

    pub fn stream_stats(&mut self, stream: &str, group: Option<&str>) -> Result<StreamStats> {
        let length: u64 = {
            let conn = self.ensure_connected()?;
            match redis::cmd("XLEN").arg(stream).query(conn) {
                Ok(n) => n,
                Err(err) => {
                    self.drop_connection();
                    return Err(redact_redis_url(&err.to_string()).into());
                }
            }
        };
        let pending = if let Some(group) = group {
            let conn = self.ensure_connected()?;
            match redis::cmd("XPENDING")
                .arg(stream)
                .arg(group)
                .query::<Value>(conn)
            {
                Ok(Value::Array(items)) => match items.first() {
                    Some(Value::Int(n)) => u64::try_from(*n).unwrap_or(0),
                    _ => 0,
                },
                Ok(_) => 0,
                Err(err) if err.to_string().contains("NOGROUP") => 0,
                Err(err) => {
                    self.drop_connection();
                    return Err(redact_redis_url(&err.to_string()).into());
                }
            }
        } else {
            0
        };
        Ok(StreamStats {
            stream: stream.to_owned(),
            length,
            pending,
        })
    }
}

fn value_as_string(v: &Value) -> Option<String> {
    match v {
        Value::BulkString(bytes) => String::from_utf8(bytes.clone()).ok(),
        Value::SimpleString(s) => Some(s.clone()),
        Value::Int(n) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_entry_list(entries_val: &Value) -> Result<Vec<StreamEntry>> {
    let Value::Array(raw_entries) = entries_val else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(raw_entries.len());
    for item in raw_entries {
        let Value::Array(pair) = item else {
            continue;
        };
        if pair.len() != 2 {
            continue;
        }
        let Some(stream_id) = value_as_string(&pair[0]) else {
            continue;
        };
        let Value::Array(kvs) = &pair[1] else {
            continue;
        };
        let mut event_id = String::new();
        let mut event_type = String::new();
        let mut payload_raw = String::new();
        let mut idx = 0;
        while idx + 1 < kvs.len() {
            if let (Some(k), Some(v)) = (value_as_string(&kvs[idx]), value_as_string(&kvs[idx + 1]))
            {
                match k.as_str() {
                    "event_id" => event_id = v,
                    "event_type" => event_type = v,
                    "payload" => payload_raw = v,
                    _ => {}
                }
            }
            idx += 2;
        }
        if event_id.is_empty() {
            event_id = stream_id.clone();
        }
        let payload = if payload_raw.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(&payload_raw)?
        };
        out.push(StreamEntry {
            stream_id,
            event_id,
            event_type,
            payload,
        });
    }
    Ok(out)
}

fn parse_xreadgroup_reply(reply: Value) -> Result<Vec<StreamEntry>> {
    match reply {
        Value::Nil => Ok(Vec::new()),
        Value::Array(streams) => {
            let mut out = Vec::new();
            for stream_item in streams {
                if let Value::Array(parts) = stream_item {
                    if parts.len() == 2 {
                        out.extend(parse_entry_list(&parts[1])?);
                    }
                }
            }
            Ok(out)
        }
        Value::Map(map) => {
            let mut out = Vec::new();
            for (_, entries) in map {
                out.extend(parse_entry_list(&entries)?);
            }
            Ok(out)
        }
        _ => Ok(Vec::new()),
    }
}

fn parse_xautoclaim_reply(reply: Value) -> Result<Vec<StreamEntry>> {
    let Value::Array(parts) = reply else {
        return Ok(Vec::new());
    };
    if parts.len() < 2 {
        return Ok(Vec::new());
    }
    parse_entry_list(&parts[1])
}
