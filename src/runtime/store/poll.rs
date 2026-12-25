use std::time::Duration;

use postgres::{Client, Statement};
use serde_json::Value;

use super::{
    accounts::{session_pepper_enabled, BatchSessionDigests},
    connect_client, score, Result, Status, StmtKey, Store,
};
use crate::runtime::poll::{PollOutcome, MAX_BATCH_SIZE};

// Keep lookups proportional to the batch. The lateral LIMITs leave the
// primary-key probes parameterized even when PostgreSQL selects a generic plan.
macro_rules! status_query {
    ($input:literal, $match_session:literal, $match_key:literal) => {
        concat!("
    SELECT active.account_id IS NOT NULL, owned.id, owned.problem_id, owned.revision,
           CASE WHEN COALESCE(contest.format = 'OI' AND NOT contest.unfrozen AND owned.contest_official, false)
                     AND task.result IS NOT NULL AND task.result <> '\"compilation_error\"'::jsonb
                THEN 'submitted'
                WHEN task.result IS NOT NULL THEN 'finished'
                WHEN task.lease_until > statement_timestamp() THEN 'running'
                ELSE 'queued' END,
           CASE WHEN COALESCE(contest.format = 'OI' AND NOT contest.unfrozen AND owned.contest_official, false)
                     AND task.result IS NOT NULL AND task.result <> '\"compilation_error\"'::jsonb
                THEN NULL::jsonb
                ELSE task.result END,
           task.submission_id,
           CASE WHEN COALESCE(contest.format = 'OI' AND NOT contest.unfrozen AND owned.contest_official, false)
                     AND task.result IS NOT NULL AND task.result <> '\"compilation_error\"'::jsonb
                THEN NULL::smallint
                ELSE task.partial_score END
    FROM ", $input, "
    LEFT JOIN LATERAL (
        SELECT account_id FROM (
            SELECT s.account_id
            FROM public.codenexus_v2_sessions AS s
            JOIN public.codenexus_v2_accounts AS a ON a.id = s.account_id
            WHERE ", $match_session, "
              AND s.expires_at > statement_timestamp() AND a.enabled
            UNION ALL
            SELECT k.account_id
            FROM public.codenexus_v2_api_keys AS k
            JOIN public.codenexus_v2_accounts AS a ON a.id = k.account_id
            WHERE ", $match_key, "
              AND k.revoked_at IS NULL
              AND (k.expires_at IS NULL OR k.expires_at > statement_timestamp())
              AND 'read' = ANY(k.scopes)
              AND a.enabled
        ) AS matched
        LIMIT 1
    ) AS active ON true
    LEFT JOIN LATERAL (
        SELECT id, problem_id, revision, language, contest_id, contest_official
        FROM public.codenexus_v2_submissions
        WHERE id = request.id AND learner_id = active.account_id
        LIMIT 1
    ) AS owned ON true
    LEFT JOIN public.codenexus_v2_contests AS contest ON contest.contest_id = owned.contest_id
    LEFT JOIN LATERAL (
        SELECT submission_id, result, lease_until, partial_score FROM public.codenexus_v2_tasks
        WHERE owned.language = 'python3' AND submission_id = owned.id
        UNION ALL
        SELECT submission_id, result, lease_until, partial_score FROM public.codenexus_v2_cpp_tasks
        WHERE owned.language <> 'python3' AND submission_id = owned.id
        LIMIT 1
    ) AS task ON true
    ORDER BY request.ordinal")
    };
}

const STATUS_QUERY: &str = status_query!(
    "unnest($1::bytea[], $2::text[]) WITH ORDINALITY AS request(token_digest, id, ordinal)",
    "s.token_digest = request.token_digest",
    "k.token_digest = request.token_digest"
);
const PEPPERED_STATUS_QUERY: &str = status_query!(
    "unnest($1::bytea[], $2::text[], $3::bytea[]) WITH ORDINALITY AS request(token_digest, id, legacy_digest, ordinal)",
    "s.token_digest IN (request.token_digest, request.legacy_digest)",
    "k.token_digest IN (request.token_digest, request.legacy_digest)"
);

impl Store {
    /// Read owner statuses in input order under one PostgreSQL statement snapshot.
    pub fn status_batch(&mut self, requests: &[(&str, &str)]) -> Result<Vec<PollOutcome>> {
        if requests.len() > MAX_BATCH_SIZE {
            return Err("poll batch exceeds maximum size".into());
        }
        if requests.is_empty() {
            return Ok(Vec::new());
        }
        let statement = self.prepare_status_batch()?;
        self.status_batch_prepared(&statement, requests.iter().copied())
    }

    pub(in crate::runtime) fn prepare_status_batch(&mut self) -> Result<Statement> {
        let query = if session_pepper_enabled() {
            PEPPERED_STATUS_QUERY
        } else {
            STATUS_QUERY
        };
        self.prepare_cached(StmtKey::StatusBatch, query)
    }

    pub(in crate::runtime) fn status_batch_prepared<'a>(
        &mut self,
        statement: &Statement,
        requests: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> Result<Vec<PollOutcome>> {
        let capacity = requests.size_hint().0;
        let mut tokens = BatchSessionDigests::with_capacity(capacity);
        let mut ids = Vec::with_capacity(capacity);
        for (token, id) in requests {
            tokens.push(token);
            ids.push((!id.contains('\0')).then_some(id));
        }
        query_statuses(&mut self.client, statement, &tokens, &ids)
    }

    pub(in crate::runtime) fn poll_connection_closed(&self) -> bool {
        self.client.is_closed()
    }

    /// Open a bounded-timeout connection for interactive read services.
    pub fn connect_for_reads(url: &str) -> Result<Self> {
        let mut client = connect_client(url, Duration::from_secs(5))?;
        client.batch_execute(
            "SET statement_timeout = '5s';
             SET idle_in_transaction_session_timeout = '30s';
             SET lock_timeout = '10s';",
        )?;
        Ok(Self::from_client(client))
    }
}

fn query_statuses(
    client: &mut Client,
    statement: &Statement,
    tokens: &BatchSessionDigests,
    ids: &[Option<&str>],
) -> Result<Vec<PollOutcome>> {
    let rows = match &tokens.legacy {
        Some(legacy) => client.query(statement, &[&tokens.primary, &ids, legacy])?,
        None => client.query(statement, &[&tokens.primary, &ids])?,
    };
    rows.into_iter()
        .map(|row| {
            if !row.get::<_, bool>(0) {
                return Ok(PollOutcome::Unauthorized);
            }
            if row.get::<_, Option<&str>>(6).is_none() {
                return Ok(PollOutcome::NotFound);
            }
            let result = row
                .get::<_, Option<Value>>(5)
                .map(serde_json::from_value)
                .transpose()?;
            Ok(PollOutcome::Found(Status {
                submission_id: row.get(1),
                problem_id: row.get(2),
                revision: row.get(3),
                state: row.get(4),
                result,
                score_basis_points: row
                    .try_get::<_, Option<i16>>(7)?
                    .map(u16::try_from)
                    .transpose()?
                    .or_else(|| result.and_then(score)),
            }))
        })
        .collect()
}
