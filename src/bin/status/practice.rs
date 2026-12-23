//! Bounded database workers for interactive practice requests.
use std::{
    collections::HashMap,
    sync::{mpsc, Arc, Mutex, RwLock},
    thread,
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use bytes::Bytes;
use codenexus_core::{
    api_keys::ApiScope,
    identity::{zeroize_string, LoginError},
    runtime::store::{PracticeInput, PracticeReceipt, Registration, MAX_PRACTICE_BATCH},
};
use codenexus_core::{
    progression::{practice_score_from_difficulty_keys, user_level},
    runtime::{
        store::{CatalogFilter, HistoryCursor, Store},
        Result,
    },
};
use hyper::StatusCode;
use serde_json::json;
use tokio::sync::oneshot;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginInput {
    id: String,
    password: String,
}

impl Drop for LoginInput {
    fn drop(&mut self) {
        zeroize_string(&mut self.password);
    }
}

pub(super) enum Action {
    Submit(PracticeInput),
    Login(LoginInput),
    Register(LoginInput),
    Profile,
    Languages,
    JudgeDetails(String),
    Catalog {
        filter: CatalogFilter,
        limit: u16,
    },
    Problem(String),
    History {
        limit: u16,
        before: Option<HistoryCursor>,
    },
}

impl Action {
    pub(super) fn history_query(query: Option<&str>) -> Option<Self> {
        let mut limit = None;
        let mut before = None;
        for field in query
            .unwrap_or("")
            .split('&')
            .filter(|field| !field.is_empty())
        {
            match field.split_once('=')? {
                ("limit", raw) if limit.is_none() => {
                    limit = Some(raw.parse::<u16>().ok().filter(|n| (1..=100).contains(n))?);
                }
                ("before", raw) if before.is_none() => {
                    let cursor: HistoryCursor =
                        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(raw).ok()?).ok()?;
                    if cursor.submission_id.contains('\0') {
                        return None;
                    }
                    before = Some(cursor);
                }
                _ => return None,
            }
        }
        Some(Self::History {
            limit: limit.unwrap_or(25),
            before,
        })
    }

    pub(super) fn catalog_query(query: Option<&str>) -> Option<Self> {
        let mut filter = CatalogFilter::default();
        let mut limit = None;
        for field in query
            .unwrap_or("")
            .split('&')
            .filter(|field| !field.is_empty())
        {
            let (key, raw) = field.split_once('=')?;
            if !super::valid_escapes(raw) {
                return None;
            }
            let raw = raw.replace('+', " ");
            let value = percent_encoding::percent_decode_str(&raw)
                .decode_utf8()
                .ok()?
                .into_owned();
            if value.is_empty() || value.contains('\0') {
                return None;
            }
            match key {
                "progress" if !filter.personal() => {
                    filter.progress = Some(serde_json::from_value(value.into()).ok()?)
                }
                "title" if filter.title.is_none() => filter.title = Some(value),
                "q" if filter.query.is_none() => filter.query = Some(value),
                "solved" if !filter.personal() => filter.solved = Some(value.parse::<bool>().ok()?),
                "id" if filter.problem_id.is_none() => filter.problem_id = Some(value),
                "tag" if filter.tag.is_none() => filter.tag = Some(value),
                "after" if filter.after.is_none() => filter.after = Some(value),
                "difficulty" if filter.difficulty.is_none() => {
                    filter.difficulty = Some(serde_json::from_value(value.into()).ok()?)
                }
                "limit" if limit.is_none() => {
                    limit = Some(
                        value
                            .parse::<u16>()
                            .ok()
                            .filter(|n| (1..=100).contains(n))?,
                    )
                }
                _ => return None,
            }
        }
        Some(Self::Catalog {
            filter,
            limit: limit.unwrap_or(25),
        })
    }

    fn execute(self, store: &mut Store, token: &str) -> Result<(StatusCode, Bytes)> {
        if let Self::Login(credentials) = self {
            return match store.open_session(&credentials.id, &credentials.password) {
                Ok(session) => Ok((
                    StatusCode::OK,
                    serde_json::to_vec(&json!({"token":session.token}))?.into(),
                )),
                Err(err) if err.is::<LoginError>() => Ok((StatusCode::UNAUTHORIZED, Bytes::new())),
                Err(err) => Err(err),
            };
        }
        if let Self::Register(credentials) = self {
            return match store.register_student(&credentials.id, &credentials.password)? {
                Registration::Created => Ok((StatusCode::CREATED, Bytes::from_static(b"{}"))),
                Registration::IdUnavailable => Ok((StatusCode::CONFLICT, Bytes::new())),
                Registration::Invalid => Ok((StatusCode::BAD_REQUEST, Bytes::new())),
            };
        }
        let principal = if token.is_empty() {
            None
        } else {
            let Some(viewer) = store.session_principal(token)? else {
                return Ok((StatusCode::UNAUTHORIZED, Bytes::new()));
            };
            if !viewer.allows(ApiScope::Read) {
                return Ok((StatusCode::FORBIDDEN, Bytes::new()));
            }
            Some(viewer)
        };
        let value = match self {
            Self::Login(_) | Self::Register(_) => unreachable!(),
            Self::Submit(_) => unreachable!("submissions use the batch path"),
            Self::Languages => json!({"languages": store.enabled_judge_languages()?}),
            Self::Catalog { filter, limit } => {
                let page = match &principal {
                    Some(viewer) => store.public_catalog(viewer, &filter, limit)?,
                    None if !filter.personal() => store.guest_catalog(&filter, limit)?,
                    None => return Ok((StatusCode::UNAUTHORIZED, Bytes::new())),
                };
                serde_json::to_value(page)?
            }
            Self::Problem(id) => {
                let Some(problem) = store.public_problem(&id)? else {
                    return Ok((StatusCode::NOT_FOUND, Bytes::new()));
                };
                serde_json::to_value(problem)?
            }
            Self::JudgeDetails(id) => {
                let Some(viewer) = principal else {
                    return Ok((StatusCode::UNAUTHORIZED, Bytes::new()));
                };
                let Some(details) = store.own_judge_details(&viewer, &id)? else {
                    return Ok((StatusCode::NOT_FOUND, Bytes::new()));
                };
                serde_json::to_value(details)?
            }
            Self::Profile => {
                let Some(viewer) = principal else {
                    return Ok((StatusCode::UNAUTHORIZED, Bytes::new()));
                };
                let by_difficulty = store.public_solved_by_difficulty(&viewer)?;
                let solved = usize::try_from(by_difficulty.values().sum::<i64>())?;
                let practice_score = practice_score_from_difficulty_keys(&by_difficulty);
                let level = user_level(usize::try_from(practice_score).unwrap_or(usize::MAX));
                let contest = store.personal_contest_rating(&viewer).ok();
                json!({
                    "user_id": viewer.id(),
                    "public_solved": solved,
                    "practice_score": practice_score,
                    "level": level.name,
                    "color": level.color,
                    "remaining_to_next": level.remaining_to_next,
                    "solved_by_difficulty": by_difficulty,
                    "contest_rating": contest.as_ref().and_then(|c| c.rating),
                    "contest_max_rating": contest.as_ref().and_then(|c| c.max_rating),
                    "contests_rated": contest.as_ref().map(|c| c.contests_rated).unwrap_or(0),
                    "contest_last_delta": contest.as_ref().and_then(|c| c.last_delta),
                    "contest_tier": contest.as_ref().and_then(|c| c.tier),
                })
            }
            Self::History { limit, before } => {
                let Some(viewer) = principal else {
                    return Ok((StatusCode::UNAUTHORIZED, Bytes::new()));
                };
                let page = store.submission_history(&viewer, before.as_ref(), limit)?;
                let next = page
                    .next
                    .map(|cursor| {
                        serde_json::to_vec(&cursor).map(|buf| URL_SAFE_NO_PAD.encode(buf))
                    })
                    .transpose()?;
                json!({"entries":page.entries, "next":next})
            }
        };
        Ok((StatusCode::OK, serde_json::to_vec(&value)?.into()))
    }
}

struct Job {
    token: String,
    read: Action,
    reply: oneshot::Sender<Result<(StatusCode, Bytes)>>,
}

const PROBLEM_CACHE_MAX: usize = 256;
const PROBLEM_CACHE_TTL: Duration = Duration::from_secs(3);

#[derive(Default)]
struct ReadCache {
    problems: HashMap<String, (Instant, Bytes)>,
    languages: Option<(Instant, Bytes)>,
}

#[derive(Clone)]
pub(super) struct PracticeService {
    practice: mpsc::SyncSender<Job>,
    credentials: mpsc::SyncSender<Job>,
    cache: Arc<RwLock<ReadCache>>,
}

impl PracticeService {
    pub(super) fn new(
        url: &str,
        practice_workers: usize,
        practice_queue: usize,
        auth_workers: usize,
        auth_queue: usize,
    ) -> Result<Self> {
        Ok(Self {
            practice: Self::start_pool(url, "practice-http", practice_workers, practice_queue)?,
            credentials: Self::start_pool(url, "auth-http", auth_workers, auth_queue)?,
            cache: Arc::new(RwLock::new(ReadCache::default())),
        })
    }

    fn start_pool(
        url: &str,
        name: &str,
        workers: usize,
        queue: usize,
    ) -> Result<mpsc::SyncSender<Job>> {
        let (send, receive) = mpsc::sync_channel::<Job>(queue);
        let receive = Arc::new(Mutex::new(receive));
        for i in 0..workers {
            let receive = receive.clone();
            let url = url.to_owned();
            thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || {
                    let mut connection = None;
                    let mut pending = None;
                    let mut reconnect_backoff_ms = 100u64;
                    loop {
                        let mut jobs = if let Some(deferred) = pending.take() {
                            vec![deferred]
                        } else {
                            let rx = receive.lock().unwrap_or_else(|err| err.into_inner());
                            let Ok(first) = rx.recv() else { break };
                            let submit = matches!(first.read, Action::Submit(_));
                            let mut jobs = vec![first];
                            while submit && jobs.len() < MAX_PRACTICE_BATCH {
                                let Ok(next) = rx.try_recv() else { break };
                                if !matches!(next.read, Action::Submit(_)) {
                                    pending = Some(next);
                                    break;
                                }
                                jobs.push(next);
                            }
                            jobs
                        };
                        jobs.retain(|job| !job.reply.is_closed());
                        if jobs.is_empty() {
                            continue;
                        }
                        if connection.is_none() {
                            match Store::connect_for_reads(&url) {
                                Ok(store) => {
                                    connection = Some(store);
                                    reconnect_backoff_ms = 100;
                                }
                                Err(err) => {
                                    tracing::error!(error = %err, "practice DB worker failed to connect");
                                    for job in jobs {
                                        let _ = job.reply.send(Err(std::io::Error::other(
                                            "database connection unavailable",
                                        )
                                        .into()));
                                    }
                                    thread::sleep(Duration::from_millis(reconnect_backoff_ms));
                                    reconnect_backoff_ms = (reconnect_backoff_ms * 2).min(2000);
                                    continue;
                                }
                            }
                        }
                        let Some(store) = connection.as_mut() else {
                            continue;
                        };
                        if matches!(jobs[0].read, Action::Submit(_)) {
                            if !submit_jobs(store, jobs) {
                                connection = None;
                            }
                        } else {
                            let job = jobs.pop().unwrap();
                            let result = job.read.execute(store, &job.token);
                            if result.is_err() {
                                connection = None;
                            }
                            let _ = job.reply.send(result);
                        }
                    }
                })?;
        }
        Ok(send)
    }

    pub(super) async fn dispatch(&self, token: &str, read: Action) -> (StatusCode, Bytes) {
        let public = match &read {
            Action::Login(_) | Action::Register(_) | Action::Problem(_) | Action::Languages => true,
            Action::Catalog { filter, .. } => !filter.personal(),
            _ => false,
        };
        if !(codenexus_core::api_keys::is_valid_bearer_token(token) || (public && token.is_empty()))
        {
            return (StatusCode::UNAUTHORIZED, Bytes::new());
        }
        // Serve hot read-mostly public payloads from a bounded concurrent RwLock TTL cache
        // so bursty traffic (e.g. contest/class start) avoids hammering PostgreSQL.
        let cache_key = if token.is_empty() {
            match &read {
                Action::Problem(id) => Some(id.clone()),
                _ => None,
            }
        } else {
            None
        };
        let is_languages = token.is_empty() && matches!(&read, Action::Languages);
        if token.is_empty() {
            if is_languages {
                if let Ok(guard) = self.cache.read() {
                    if let Some((at, body)) = &guard.languages {
                        if at.elapsed() < PROBLEM_CACHE_TTL {
                            return (StatusCode::OK, body.clone());
                        }
                    }
                }
            } else if let Some(key) = &cache_key {
                if let Ok(guard) = self.cache.read() {
                    if let Some((at, body)) = guard.problems.get(key) {
                        if at.elapsed() < PROBLEM_CACHE_TTL {
                            return (StatusCode::OK, body.clone());
                        }
                    }
                }
            }
        }
        let (reply, result) = oneshot::channel();
        let queue = if matches!(read, Action::Login(_) | Action::Register(_)) {
            &self.credentials
        } else {
            &self.practice
        };
        if queue
            .try_send(Job {
                token: token.to_owned(),
                read,
                reply,
            })
            .is_ok()
        {
            if let Ok(Ok(Ok(response))) =
                tokio::time::timeout(Duration::from_secs(30), result).await
            {
                if response.0 == StatusCode::OK {
                    if is_languages {
                        if let Ok(mut guard) = self.cache.write() {
                            guard.languages = Some((Instant::now(), response.1.clone()));
                        }
                    } else if let Some(key) = cache_key {
                        if let Ok(mut guard) = self.cache.write() {
                            if guard.problems.len() >= PROBLEM_CACHE_MAX
                                && !guard.problems.contains_key(&key)
                            {
                                let now = Instant::now();
                                guard.problems.retain(|_, (at, _)| {
                                    now.duration_since(*at) < PROBLEM_CACHE_TTL
                                });
                                if guard.problems.len() >= PROBLEM_CACHE_MAX {
                                    if let Some(oldest) = guard
                                        .problems
                                        .iter()
                                        .min_by_key(|(_, (at, _))| *at)
                                        .map(|(k, _)| k.clone())
                                    {
                                        guard.problems.remove(&oldest);
                                    }
                                }
                            }
                            guard
                                .problems
                                .insert(key, (Instant::now(), response.1.clone()));
                        }
                    }
                }
                return response;
            }
        }
        (StatusCode::SERVICE_UNAVAILABLE, Bytes::new())
    }
}

fn submit_jobs(store: &mut Store, jobs: Vec<Job>) -> bool {
    let requests: Vec<_> = jobs
        .iter()
        .map(|job| match &job.read {
            Action::Submit(input) => (job.token.as_str(), input),
            _ => unreachable!(),
        })
        .collect();
    let Ok(receipts) = store.submit_practice_batch(&requests) else {
        return false;
    };
    for (job, receipt) in jobs.into_iter().zip(receipts) {
        let result = match receipt {
            None => (StatusCode::UNAUTHORIZED, Bytes::new()),
            Some(PracticeReceipt::Queued(id)) => (
                StatusCode::ACCEPTED,
                Bytes::from(json!({"submission_id":id}).to_string()),
            ),
            Some(PracticeReceipt::Unpublished) => (StatusCode::NOT_FOUND, Bytes::new()),
            Some(PracticeReceipt::Conflict) => (StatusCode::CONFLICT, Bytes::new()),
            Some(PracticeReceipt::Invalid) => (StatusCode::BAD_REQUEST, Bytes::new()),
            Some(PracticeReceipt::LanguageDisabled) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Bytes::from_static(br#"{"error":"language_disabled"}"#),
            ),
        };
        let _ = job.reply.send(Ok(result));
    }
    true
}
