use postgres::{Client, Statement};
use serde_json::Value;

use super::{accounts::digest, score, Result, Status, Store};
use crate::runtime::poll::{PollOutcome, MAX_BATCH_SIZE};

// Keep lookups proportional to the batch. The lateral LIMITs leave the
// primary-key probes parameterized even when PostgreSQL selects a generic plan.
const STATUS_QUERY: &str = "
    SELECT active.account_id IS NOT NULL, owned.id, owned.problem_id, owned.revision,
           CASE WHEN task.result IS NOT NULL THEN 'finished'
                WHEN task.lease_until > statement_timestamp() THEN 'running'
                ELSE 'queued' END, task.result, task.submission_id, task.partial_score
    FROM unnest($1::bytea[], $2::text[]) WITH ORDINALITY AS request(token_digest, id, ordinal)
    LEFT JOIN LATERAL (
        SELECT s.account_id
        FROM public.codenexus_v2_sessions AS s
        JOIN public.codenexus_v2_accounts AS a ON a.id = s.account_id
        WHERE s.token_digest = request.token_digest
          AND s.expires_at > statement_timestamp() AND a.enabled
        LIMIT 1
    ) AS active ON true
    LEFT JOIN LATERAL (
        SELECT id, problem_id, revision, language
        FROM public.codenexus_v2_submissions
        WHERE id = request.id AND learner_id = active.account_id
        LIMIT 1
    ) AS owned ON true
    LEFT JOIN LATERAL (
        SELECT submission_id, result, lease_until, partial_score FROM public.codenexus_v2_tasks
        WHERE owned.language = 'python3' AND submission_id = owned.id
        UNION ALL
        SELECT submission_id, result, lease_until, partial_score FROM public.codenexus_v2_cpp_tasks
        WHERE owned.language = 'cpp' AND submission_id = owned.id
        LIMIT 1
    ) AS task ON true
    ORDER BY request.ordinal";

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
        Ok(self.client.prepare(STATUS_QUERY)?)
    }

    pub(in crate::runtime) fn status_batch_prepared<'a>(
        &mut self,
        statement: &Statement,
        requests: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> Result<Vec<PollOutcome>> {
        let (tokens, ids): (Vec<_>, Vec<_>) = requests
            .map(|(token, id)| {
                let id = (!id.contains('\0')).then_some(id);
                (digest(token), id)
            })
            .unzip();
        query_statuses(&mut self.client, statement, &tokens, &ids)
    }

    pub(in crate::runtime) fn poll_connection_closed(&self) -> bool {
        self.client.is_closed()
    }

    /// Open a bounded-timeout connection for interactive read services.
    pub fn connect_for_reads(url: &str) -> Result<Self> {
        let mut config: postgres::Config = url.parse()?;
        config.connect_timeout(std::time::Duration::from_secs(5));
        let mut client = config.connect(postgres::NoTls)?;
        client.batch_execute("SET statement_timeout = '5s'")?;
        Ok(Self {
            client,
            standings: super::standings::StandingsCache::default(),
            practice_insert: None,
            practice_batch: None,
        })
    }
}

fn query_statuses(
    client: &mut Client,
    statement: &Statement,
    tokens: &[Option<Vec<u8>>],
    ids: &[Option<&str>],
) -> Result<Vec<PollOutcome>> {
    client
        .query(statement, &[&tokens, &ids])?
        .into_iter()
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
