use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use tokio::sync::Semaphore;

struct Bucket {
    tokens: f64,
    updated: Instant,
}

struct Peers {
    buckets: HashMap<IpAddr, Bucket>,
    last_cleanup: Instant,
}

pub(super) enum Admission {
    Allowed,
    RateLimited(u64),
    AtCapacity,
}

pub(super) struct AuthAdmission {
    peers: Mutex<Peers>,
    rate: f64,
    burst: f64,
    capacity: usize,
    pub(super) uploads: Semaphore,
}

impl AuthAdmission {
    pub(super) fn new(rate: usize, burst: usize, capacity: usize, uploads: usize) -> Self {
        Self {
            peers: Mutex::new(Peers {
                buckets: HashMap::new(),
                last_cleanup: Instant::now(),
            }),
            rate: rate as f64,
            burst: burst as f64,
            capacity,
            uploads: Semaphore::new(uploads),
        }
    }

    pub(super) fn admit(&self, ip: IpAddr) -> Admission {
        let mut peers = self.peers.lock().unwrap();
        let now = Instant::now();
        if !peers.buckets.contains_key(&ip) {
            if peers.buckets.len() == self.capacity
                && now.duration_since(peers.last_cleanup) >= Duration::from_secs(1)
            {
                peers.buckets.retain(|_, bucket| {
                    bucket.tokens + now.duration_since(bucket.updated).as_secs_f64() * self.rate
                        < self.burst
                });
                peers.last_cleanup = now;
            }
            if peers.buckets.len() == self.capacity {
                return Admission::AtCapacity;
            }
        }
        let bucket = peers.buckets.entry(ip).or_insert(Bucket {
            tokens: self.burst,
            updated: now,
        });
        bucket.tokens = (bucket.tokens
            + now.duration_since(bucket.updated).as_secs_f64() * self.rate)
            .min(self.burst);
        bucket.updated = now;
        if bucket.tokens < 1.0 {
            return Admission::RateLimited(((1.0 - bucket.tokens) / self.rate).ceil() as u64);
        }
        bucket.tokens -= 1.0;
        Admission::Allowed
    }
}
