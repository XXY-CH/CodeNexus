use std::io;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand_core::{OsRng, RngCore};

use super::{
    run_command, CommandResult, Result, CONTAINER_LABEL_MANAGED, CONTAINER_NAME_PREFIX,
    DOCKER_RM_TIMEOUT, DOCKER_TIMEOUT, OUTPUT_LIMIT,
};

pub(super) static CONTAINERS_SPAWNED: AtomicU64 = AtomicU64::new(0);
pub(super) static CONTAINERS_RETRIED: AtomicU64 = AtomicU64::new(0);
pub(super) static CONTAINERS_REAPED: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerPoolStats {
    pub spawned: u64,
    pub retried: u64,
    pub reaped: u64,
    pub active: usize,
    pub limit: usize,
}

pub(super) struct DockerSlotPool {
    limit: usize,
    active: Mutex<usize>,
    available: Condvar,
}

impl DockerSlotPool {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(1, 128),
            active: Mutex::new(0),
            available: Condvar::new(),
        }
    }

    pub(super) fn acquire(&self) -> DockerSlotGuard<'_> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while *active >= self.limit {
            active = self
                .available
                .wait(active)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *active += 1;
        DockerSlotGuard { pool: self }
    }

    pub(super) fn acquire_with_timeout(&self, wait: Duration) -> io::Result<DockerSlotGuard<'_>> {
        let active = self.active.lock().unwrap_or_else(|err| err.into_inner());
        let (mut active, _) = self
            .available
            .wait_timeout_while(active, wait, |count| *count >= self.limit)
            .unwrap_or_else(|err| err.into_inner());
        if *active >= self.limit {
            return Err(io::Error::other(
                "No Docker slot available within compile lease",
            ));
        }
        *active += 1;
        Ok(DockerSlotGuard { pool: self })
    }

    pub(super) fn active_count(&self) -> usize {
        *self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub(super) struct DockerSlotGuard<'a> {
    pool: &'a DockerSlotPool,
}

impl Drop for DockerSlotGuard<'_> {
    fn drop(&mut self) {
        let mut active = self
            .pool
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *active = active.saturating_sub(1);
        self.pool.available.notify_one();
    }
}

pub(super) fn global_docker_pool() -> &'static DockerSlotPool {
    static POOL: OnceLock<DockerSlotPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let configured = std::env::var("CODENEXUS_DOCKER_MAX_CONCURRENT")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(16);
        DockerSlotPool::new(configured)
    })
}

pub(super) fn acquire_docker_slot() -> DockerSlotGuard<'static> {
    global_docker_pool().acquire()
}

pub(super) fn docker_overhead_timeout() -> Duration {
    static OVERHEAD: OnceLock<Duration> = OnceLock::new();
    *OVERHEAD.get_or_init(|| {
        let secs = std::env::var("CODENEXUS_DOCKER_OVERHEAD_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map(|s| s.clamp(5, 60))
            .unwrap_or(DOCKER_TIMEOUT.as_secs());
        Duration::from_secs(secs)
    })
}

pub fn container_pool_stats() -> ContainerPoolStats {
    let pool = global_docker_pool();
    ContainerPoolStats {
        spawned: CONTAINERS_SPAWNED.load(Ordering::Relaxed),
        retried: CONTAINERS_RETRIED.load(Ordering::Relaxed),
        reaped: CONTAINERS_REAPED.load(Ordering::Relaxed),
        active: pool.active_count(),
        limit: pool.limit,
    }
}

pub(super) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(super) fn generate_container_name() -> Result<String> {
    let mut random = [0; 16];
    OsRng.try_fill_bytes(&mut random)?;
    Ok(format!(
        "{CONTAINER_NAME_PREFIX}{:032x}",
        u128::from_be_bytes(random)
    ))
}

pub(super) fn select_stale_containers(
    ps_output: &str,
    now_secs: u64,
    max_age_secs: u64,
) -> Vec<String> {
    let mut stale = Vec::new();
    for line in ps_output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let Some(name) = parts.next().map(str::trim) else {
            continue;
        };
        if !name.starts_with(CONTAINER_NAME_PREFIX)
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            continue;
        }
        let created_raw = parts.next().map(str::trim).unwrap_or("");
        let state = parts.next().map(str::trim).unwrap_or("");
        // A normal docker run passes through created before the daemon starts
        // the process. Only age can distinguish a stranded creation from a live one.
        let is_dead_state = matches!(state, "exited" | "dead");
        let is_expired = created_raw
            .parse::<u64>()
            .ok()
            .is_some_and(|ts| now_secs.saturating_sub(ts) >= max_age_secs);
        if is_dead_state || is_expired {
            stale.push(name.to_owned());
        }
    }
    stale.sort();
    stale.dedup();
    stale
}

/// Remove dead, exited, or age-expired `codenexus-judge-*` containers so sustained
/// parallel judging never leaks overlayfs/cgroup/containerd slots across daemon glitches
/// or worker restarts.
pub fn reap_stale_containers(max_age_secs: u64) -> usize {
    let now = now_unix_secs();
    let mut candidates = Vec::new();

    let mut list_labeled = Command::new("docker");
    list_labeled.args([
        "ps",
        "-a",
        "--filter",
        &format!("label={CONTAINER_LABEL_MANAGED}"),
        "--format",
        "{{.Names}}\t{{.Label \"codenexus.created_at\"}}\t{{.State}}",
    ]);
    if let Ok(CommandResult::Exited(status, stdout, _)) =
        run_command(&mut list_labeled, None, 256 * 1024, DOCKER_RM_TIMEOUT)
    {
        if status.success() {
            candidates.extend(select_stale_containers(
                &String::from_utf8_lossy(&stdout),
                now,
                max_age_secs,
            ));
        }
    }

    // Also catch any unlabeled exited/dead judge containers from older binaries.
    let mut list_legacy = Command::new("docker");
    list_legacy.args([
        "ps",
        "-a",
        "--filter",
        &format!("name=^{CONTAINER_NAME_PREFIX}"),
        "--filter",
        "status=exited",
        "--filter",
        "status=dead",
        "--format",
        "{{.Names}}\t0\texited",
    ]);
    if let Ok(CommandResult::Exited(status, stdout, _)) =
        run_command(&mut list_legacy, None, 256 * 1024, DOCKER_RM_TIMEOUT)
    {
        if status.success() {
            candidates.extend(select_stale_containers(
                &String::from_utf8_lossy(&stdout),
                now,
                max_age_secs,
            ));
        }
    }

    candidates.sort();
    candidates.dedup();
    if candidates.is_empty() {
        return 0;
    }

    let mut reaped = 0usize;
    for chunk in candidates.chunks(32) {
        let mut rm = Command::new("docker");
        rm.args(["rm", "--force"]);
        rm.args(chunk);
        if let Ok(CommandResult::Exited(status, _, _)) =
            run_command(&mut rm, None, OUTPUT_LIMIT, DOCKER_RM_TIMEOUT)
        {
            if status.success() {
                reaped += chunk.len();
            } else {
                // Retry individually if one container vanished concurrently.
                for name in chunk {
                    if force_remove_container(name) {
                        reaped += 1;
                    }
                }
            }
        }
    }
    if reaped > 0 {
        CONTAINERS_REAPED.fetch_add(reaped as u64, Ordering::Relaxed);
    }
    reaped
}

/// Spawn a low-overhead maintenance thread that periodically reaps orphaned judge
/// containers while the worker or sample runner is alive.
pub fn spawn_container_reaper(interval_secs: u64, max_age_secs: u64, stop: Arc<AtomicBool>) {
    let interval_secs = interval_secs.clamp(15, 600);
    let max_age_secs = max_age_secs.clamp(30, 3600);
    let _ = thread::Builder::new()
        .name("docker-reaper".into())
        .spawn(move || {
            let initial = reap_stale_containers(max_age_secs);
            if initial > 0 {
                tracing::info!(reaped = initial, "reaped stale judge containers on startup");
            }
            let mut elapsed = 0u64;
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(1));
                elapsed += 1;
                if elapsed >= interval_secs {
                    elapsed = 0;
                    let reaped = reap_stale_containers(max_age_secs);
                    if reaped > 0 {
                        tracing::warn!(
                            reaped,
                            "reaped orphaned judge containers during maintenance sweep"
                        );
                    }
                }
            }
        });
}

pub(super) fn force_remove_container(name: &str) -> bool {
    for attempt in 0..2 {
        let mut remove = Command::new("docker");
        remove.args(["rm", "--force", name]);
        if let Ok(CommandResult::Exited(status, _, stderr)) =
            run_command(&mut remove, None, OUTPUT_LIMIT, DOCKER_RM_TIMEOUT)
        {
            if status.success() {
                return true;
            }
            let msg = String::from_utf8_lossy(&stderr).to_ascii_lowercase();
            if msg.contains("no such container") {
                return false;
            }
        }
        if attempt == 0 {
            thread::sleep(Duration::from_millis(150));
        }
    }
    false
}
