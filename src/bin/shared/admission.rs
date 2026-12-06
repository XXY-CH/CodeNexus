use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::Mutex,
    time::{Duration, Instant},
};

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

pub(super) struct IpAdmission {
    peers: Mutex<Peers>,
    rate: f64,
    burst: f64,
    capacity: usize,
}

/// Normalize peer IPs so IPv4-mapped IPv6 addresses coalesce with IPv4 and
/// non-loopback IPv6 peers are bucketed by `/64` prefix to block address-rotation bypasses.
fn normalize_peer(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) if !v6.is_loopback() => {
            let prefix = u128::from(v6) & 0xffff_ffff_ffff_ffff_0000_0000_0000_0000;
            IpAddr::V6(Ipv6Addr::from(prefix))
        }
        canonical => canonical,
    }
}

impl IpAdmission {
    pub(super) fn new(rate: usize, burst: usize, capacity: usize) -> Self {
        let rate = rate.max(1);
        let burst = burst.max(1);
        let capacity = capacity.max(1);
        Self {
            peers: Mutex::new(Peers {
                buckets: HashMap::with_capacity(capacity.min(1024)),
                last_cleanup: Instant::now(),
            }),
            rate: rate as f64,
            burst: burst as f64,
            capacity,
        }
    }

    pub(super) fn admit(&self, ip: IpAddr) -> Admission {
        let key = normalize_peer(ip);
        let now = Instant::now();
        let mut peers = self.peers.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(bucket) = peers.buckets.get_mut(&key) {
            let elapsed = now.saturating_duration_since(bucket.updated).as_secs_f64();
            bucket.tokens = (bucket.tokens + elapsed * self.rate).min(self.burst);
            bucket.updated = now;
            if bucket.tokens < 1.0 {
                let wait = ((1.0 - bucket.tokens) / self.rate).ceil() as u64;
                return Admission::RateLimited(wait.max(1));
            }
            bucket.tokens -= 1.0;
            return Admission::Allowed;
        }
        let need_cleanup = (peers.buckets.len() >= self.capacity
            && now.saturating_duration_since(peers.last_cleanup) >= Duration::from_secs(1))
            || (peers.buckets.len() > self.capacity / 2
                && now.saturating_duration_since(peers.last_cleanup) >= Duration::from_secs(60));
        if need_cleanup {
            peers.buckets.retain(|_, bucket| {
                bucket.tokens
                    + now.saturating_duration_since(bucket.updated).as_secs_f64() * self.rate
                    < self.burst
            });
            peers.last_cleanup = now;
        }
        if peers.buckets.len() >= self.capacity {
            return Admission::AtCapacity;
        }
        peers.buckets.insert(
            key,
            Bucket {
                tokens: self.burst - 1.0,
                updated: now,
            },
        );
        Admission::Allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv6_peers_in_same_64_share_bucket_and_mapped_ipv4_coalesces() {
        let limiter = IpAdmission::new(1, 1, 4);
        let a: IpAddr = "2001:db8:abcd:1234::1".parse().unwrap();
        let b: IpAddr = "2001:db8:abcd:1234::9999".parse().unwrap();
        let c: IpAddr = "2001:db8:abcd:1235::1".parse().unwrap();
        assert!(matches!(limiter.admit(a), Admission::Allowed));
        assert!(matches!(limiter.admit(b), Admission::RateLimited(1)));
        assert!(matches!(limiter.admit(c), Admission::Allowed));

        let v4: IpAddr = "192.0.2.10".parse().unwrap();
        let mapped: IpAddr = "::ffff:192.0.2.10".parse().unwrap();
        assert!(matches!(limiter.admit(v4), Admission::Allowed));
        assert!(matches!(limiter.admit(mapped), Admission::RateLimited(1)));
    }

    #[test]
    fn capacity_bounds_peer_table() {
        let limiter = IpAdmission::new(1, 1, 2);
        assert!(matches!(
            limiter.admit("192.0.2.1".parse().unwrap()),
            Admission::Allowed
        ));
        assert!(matches!(
            limiter.admit("192.0.2.2".parse().unwrap()),
            Admission::Allowed
        ));
        assert!(matches!(
            limiter.admit("192.0.2.3".parse().unwrap()),
            Admission::AtCapacity
        ));
    }
}
