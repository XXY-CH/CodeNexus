//! Bounded database workers for interactive practice requests.
use std::{
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use bytes::Bytes;
use codenexus_core::{ide::Language, identity::LoginError, runtime::store::PracticeReceipt};
use codenexus_core::{
    progression::user_level,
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
pub(super) struct PracticeInput {
    problem_id: String,
    revision: String,
    request_id: String,
    language: String,
    source: String,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginInput {
    id: String,
    password: String,
}

pub(super) enum Action {
    Submit(PracticeInput),
    Login(LoginInput),
    Profile,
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
            let value = percent_encoding::percent_decode_str(raw)
                .decode_utf8()
                .ok()?
                .into_owned();
            if value.is_empty() || value.contains('\0') {
                return None;
            }
            match key {
                "solved" if filter.solved.is_none() => {
                    filter.solved = Some(value.parse::<bool>().ok()?)
                }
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
        let Some(principal) = store.session_principal(token)? else {
            return Ok((StatusCode::UNAUTHORIZED, Bytes::new()));
        };
        let value = match self {
            Self::Login(_) => unreachable!(),
            Self::Submit(input) => {
                let language = match input.language.as_str() {
                    "python3" => Language::Python3,
                    "cpp" => Language::Cpp,
                    _ => return Ok((StatusCode::BAD_REQUEST, Bytes::new())),
                };
                return Ok(
                    match store.submit_public_practice(
                        &principal,
                        &input.problem_id,
                        &input.revision,
                        &input.request_id,
                        language,
                        &input.source,
                    )? {
                        PracticeReceipt::Queued(id) => (
                            StatusCode::ACCEPTED,
                            serde_json::to_vec(&json!({"submission_id":id}))?.into(),
                        ),
                        PracticeReceipt::Conflict => (StatusCode::CONFLICT, Bytes::new()),
                        PracticeReceipt::Invalid => (StatusCode::BAD_REQUEST, Bytes::new()),
                        PracticeReceipt::Unpublished => (StatusCode::NOT_FOUND, Bytes::new()),
                    },
                );
            }
            Self::Catalog { filter, limit } => {
                serde_json::to_value(store.public_catalog(&principal, &filter, limit)?)?
            }
            Self::Problem(id) => {
                let Some(problem) = store.public_problem(&id)? else {
                    return Ok((StatusCode::NOT_FOUND, Bytes::new()));
                };
                serde_json::to_value(problem)?
            }
            Self::Profile => {
                let solved = usize::try_from(store.public_solved_count(&principal)?)?;
                let level = user_level(solved);
                json!({"user_id": principal.id(), "public_solved": solved, "level": level.name,
                    "color": level.color, "remaining_to_next": level.remaining_to_next})
            }
            Self::History { limit, before } => {
                let page = store.submission_history(&principal, before.as_ref(), limit)?;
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

#[derive(Clone)]
pub(super) struct PracticeService(mpsc::SyncSender<Job>);

impl PracticeService {
    pub(super) fn new(url: &str) -> Result<Self> {
        let (send, receive) = mpsc::sync_channel::<Job>(512);
        let receive = Arc::new(Mutex::new(receive));
        for i in 0..4 {
            let receive = receive.clone();
            let url = url.to_owned();
            thread::Builder::new()
                .name(format!("practice-http-{i}"))
                .spawn(move || {
                    let mut connection = None;
                    loop {
                        let job = receive.lock().unwrap().recv();
                        let Ok(job) = job else { break };
                        if job.reply.is_closed() {
                            continue;
                        }
                        let result = (|| {
                            if connection.is_none() {
                                connection = Some(Store::connect_for_reads(&url)?);
                            }
                            job.read.execute(connection.as_mut().unwrap(), &job.token)
                        })();
                        if result.is_err() {
                            connection = None;
                        }
                        let _ = job.reply.send(result);
                    }
                })?;
        }
        Ok(Self(send))
    }

    pub(super) async fn dispatch(&self, token: &str, read: Action) -> (StatusCode, Bytes) {
        if !matches!(read, Action::Login(_)) && token.len() != 43 {
            return (StatusCode::UNAUTHORIZED, Bytes::new());
        }
        let (reply, result) = oneshot::channel();
        if self
            .0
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
                return response;
            }
        }
        (StatusCode::SERVICE_UNAVAILABLE, Bytes::new())
    }
}
