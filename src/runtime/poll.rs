//! Bounded ingress for independently arriving owner status reads.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use postgres::Statement;
use tokio::sync::oneshot;

use super::store::{Status, Store};
use super::Result;

pub const MAX_BATCH_SIZE: usize = 1024;
const MAX_WORKERS: usize = 32;
const MAX_QUEUE_CAPACITY: usize = 65_536;
const MAX_OUTSTANDING_ID_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub enum PollOutcome {
    Unauthorized,
    NotFound,
    Found(Status),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PollError {
    Overloaded,
    Closed,
    Unavailable,
}

impl std::fmt::Display for PollError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Overloaded => "status poll queue is full",
            Self::Closed => "status poll dispatcher is closed",
            Self::Unavailable => "status poll database is unavailable",
        })
    }
}

impl std::error::Error for PollError {}

#[derive(Clone, Copy, Debug)]
pub struct PollConfig {
    pub workers: usize,
    pub queue_capacity: usize,
    pub batch_size: usize,
    pub coalesce_for: Duration,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            workers: 4,
            queue_capacity: 32_768,
            batch_size: 256,
            coalesce_for: Duration::from_millis(1),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct PollStats {
    pub accepted: u64,
    pub batches: u64,
    pub database_errors: u64,
    pub queued: usize,
}

pub type PollReply = oneshot::Receiver<std::result::Result<PollOutcome, PollError>>;

struct Job {
    token: String,
    id: String,
    queued_at: Instant,
    reply: oneshot::Sender<std::result::Result<PollOutcome, PollError>>,
}

struct Queue {
    jobs: VecDeque<Job>,
    closed: bool,
    outstanding_id_bytes: usize,
}

struct Shared {
    config: PollConfig,
    queue: Mutex<Queue>,
    ready: Condvar,
    accepted: AtomicU64,
    batches: AtomicU64,
    database_errors: AtomicU64,
}

impl Shared {
    fn next_batch(&self, batch: &mut Vec<Job>) {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            let Some(first) = queue.jobs.front() else {
                if queue.closed {
                    return;
                }
                queue = self
                    .ready
                    .wait(queue)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                continue;
            };
            let wait = self
                .config
                .coalesce_for
                .saturating_sub(first.queued_at.elapsed());
            if queue.closed || queue.jobs.len() >= self.config.batch_size || wait.is_zero() {
                let count = queue.jobs.len().min(self.config.batch_size);
                batch.extend(queue.jobs.drain(..count));
                if !queue.jobs.is_empty() {
                    self.ready.notify_one();
                }
                return;
            }
            queue = self
                .ready
                .wait_timeout(queue, wait)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }
}

pub struct PollDispatcher {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl PollDispatcher {
    /// Start a fixed set of blocking database workers and prepare their statements.
    pub fn new(url: &str, config: PollConfig) -> Result<Self> {
        if !(1..=MAX_WORKERS).contains(&config.workers)
            || !(1..=MAX_QUEUE_CAPACITY).contains(&config.queue_capacity)
            || !(1..=MAX_BATCH_SIZE).contains(&config.batch_size)
            || config.batch_size > config.queue_capacity
            || config.coalesce_for > Duration::from_secs(1)
        {
            return Err("invalid status poll configuration".into());
        }
        let mut dispatcher = Self {
            shared: Arc::new(Shared {
                config,
                queue: Mutex::new(Queue {
                    jobs: VecDeque::with_capacity(config.queue_capacity),
                    closed: false,
                    outstanding_id_bytes: 0,
                }),
                ready: Condvar::new(),
                accepted: AtomicU64::new(0),
                batches: AtomicU64::new(0),
                database_errors: AtomicU64::new(0),
            }),
            workers: Vec::with_capacity(config.workers),
        };
        let url: Arc<str> = Arc::from(url);
        let (ready, started) = mpsc::channel();
        for index in 0..config.workers {
            let shared = Arc::clone(&dispatcher.shared);
            let url = Arc::clone(&url);
            let ready = ready.clone();
            dispatcher.workers.push(
                thread::Builder::new()
                    .name(format!("codenexus-poll-{index}"))
                    .spawn(move || {
                        let mut connection = match open_connection(&url) {
                            Ok(connection) => {
                                let _ = ready.send(Ok(()));
                                Some(connection)
                            }
                            Err(error) => {
                                let _ = ready.send(Err(error));
                                return;
                            }
                        };
                        drop(ready);
                        let mut batch = Vec::with_capacity(shared.config.batch_size);
                        loop {
                            shared.next_batch(&mut batch);
                            if batch.is_empty() {
                                break;
                            }
                            run_batch(&shared, &url, &mut connection, &mut batch);
                        }
                    })?,
            );
        }
        drop(ready);
        for _ in 0..config.workers {
            started.recv()??;
        }
        Ok(dispatcher)
    }

    /// Enqueue one owner read and return its independent asynchronous reply.
    pub fn submit(&self, token: &str, id: &str) -> std::result::Result<PollReply, PollError> {
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if queue.closed {
            return Err(PollError::Closed);
        }
        if queue.jobs.len() >= self.shared.config.queue_capacity
            || id.len() > MAX_OUTSTANDING_ID_BYTES - queue.outstanding_id_bytes
        {
            return Err(PollError::Overloaded);
        }
        let (reply, receive) = oneshot::channel();
        let token = if crate::api_keys::is_valid_bearer_token(token) {
            token
        } else {
            ""
        };
        queue.outstanding_id_bytes += id.len();
        queue.jobs.push_back(Job {
            token: token.to_owned(),
            id: id.to_owned(),
            queued_at: Instant::now(),
            reply,
        });
        self.shared.accepted.fetch_add(1, Relaxed);
        let count = queue.jobs.len();
        drop(queue);
        if count == 1 || count.is_multiple_of(self.shared.config.batch_size) {
            self.shared.ready.notify_one();
        }
        Ok(receive)
    }

    /// Reject new requests and wake workers to drain every accepted request.
    pub fn close(&self) {
        self.shared
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .closed = true;
        self.shared.ready.notify_all();
    }

    pub fn stats(&self) -> PollStats {
        PollStats {
            accepted: self.shared.accepted.load(Relaxed),
            batches: self.shared.batches.load(Relaxed),
            database_errors: self.shared.database_errors.load(Relaxed),
            queued: self
                .shared
                .queue
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .jobs
                .len(),
        }
    }
}

impl Drop for PollDispatcher {
    fn drop(&mut self) {
        self.close();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn open_connection(url: &str) -> Result<(Store, Statement)> {
    let mut store = Store::connect_for_reads(url)?;
    let statement = store.prepare_status_batch()?;
    Ok((store, statement))
}

fn run_batch(
    shared: &Shared,
    url: &str,
    connection: &mut Option<(Store, Statement)>,
    batch: &mut Vec<Job>,
) {
    shared.batches.fetch_add(1, Relaxed);
    let id_bytes: usize = batch.iter().map(|job| job.id.len()).sum();
    let result = (|| {
        if connection.is_none() {
            *connection = Some(open_connection(url)?);
        }
        let (store, statement) = connection.as_mut().unwrap();
        store.status_batch_prepared(
            statement,
            batch
                .iter()
                .map(|job| (job.token.as_str(), job.id.as_str())),
        )
    })();
    match result {
        Ok(outcomes) if outcomes.len() == batch.len() => {
            for (job, outcome) in batch.drain(..).zip(outcomes) {
                let _ = job.reply.send(Ok(outcome));
            }
        }
        _ => {
            shared.database_errors.fetch_add(1, Relaxed);
            if connection
                .as_ref()
                .is_some_and(|(store, _)| store.poll_connection_closed())
            {
                *connection = None;
            }
            for job in batch.drain(..) {
                let _ = job.reply.send(Err(PollError::Unavailable));
            }
        }
    }
    self_outstanding_release(shared, id_bytes);
}

fn self_outstanding_release(shared: &Shared, id_bytes: usize) {
    shared
        .queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .outstanding_id_bytes -= id_bytes;
}
