use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use super::Admission;

const INTERVAL: Duration = Duration::from_secs(12);
const BURST: u32 = 5;
const CAPACITY: usize = 16_384;

// The time when all tokens have refilled encodes the entire bucket. A rejected
// request never moves that deadline. Digests bound storage even for invalid IDs.
#[derive(Default)]
pub(super) struct LoginAdmission {
    buckets: Mutex<Buckets>,
}

#[derive(Default)]
struct Buckets {
    full_at: HashMap<[u8; 32], Instant>,
    next_cleanup: Option<Instant>,
}

impl LoginAdmission {
    pub(super) fn admit(&self, key: [u8; 32]) -> Admission {
        let mut buckets = self.buckets.lock().unwrap_or_else(|err| err.into_inner());
        buckets.admit(key, Instant::now())
    }

    // The verified temporary password and its replacement form one login.
    pub(super) fn refund_challenge(&self, key: [u8; 32]) {
        let mut buckets = self.buckets.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(deadline) = buckets.full_at.get_mut(&key) {
            *deadline -= INTERVAL;
        }
    }
}

impl Buckets {
    fn admit(&mut self, key: [u8; 32], now: Instant) -> Admission {
        if self.full_at.len() >= CAPACITY && !self.full_at.contains_key(&key) {
            if self.next_cleanup.is_none_or(|next| now >= next) {
                self.full_at.retain(|_, deadline| *deadline > now);
                self.next_cleanup = Some(now + Duration::from_secs(1));
            }
            if self.full_at.len() >= CAPACITY {
                return Admission::AtCapacity;
            }
        }
        let deadline = self.full_at.entry(key).or_insert(now);
        let next = now.max(*deadline) + INTERVAL;
        let limit = now + INTERVAL * BURST;
        if next > limit {
            return Admission::RateLimited((next - limit).as_secs_f64().ceil() as u64);
        }
        *deadline = next;
        Admission::Allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_requests_do_not_extend_the_wait() {
        let mut buckets = Buckets::default();
        let now = Instant::now();
        for _ in 0..BURST {
            assert!(matches!(buckets.admit([1; 32], now), Admission::Allowed));
        }
        assert!(matches!(buckets.admit([2; 32], now), Admission::Allowed));
        let almost = now + INTERVAL - Duration::from_millis(1);
        assert!(matches!(
            buckets.admit([1; 32], almost),
            Admission::RateLimited(1)
        ));
        assert!(matches!(
            buckets.admit([1; 32], now + INTERVAL),
            Admission::Allowed
        ));
        assert!(matches!(
            buckets.admit([1; 32], now + INTERVAL),
            Admission::RateLimited(12)
        ));
    }

    #[test]
    fn distinct_ids_are_bounded_and_expire() {
        let mut buckets = Buckets::default();
        let now = Instant::now();
        for i in 0..CAPACITY {
            let mut key = [0; 32];
            key[..8].copy_from_slice(&(i as u64).to_be_bytes());
            assert!(matches!(buckets.admit(key, now), Admission::Allowed));
        }
        assert!(matches!(
            buckets.admit([255; 32], now),
            Admission::AtCapacity
        ));
        assert!(matches!(buckets.admit([0; 32], now), Admission::Allowed));
        assert!(matches!(
            buckets.admit([255; 32], now + INTERVAL),
            Admission::Allowed
        ));
        assert_eq!(buckets.full_at.len(), 2);
    }
}
