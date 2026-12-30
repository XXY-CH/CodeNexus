use codenexus_contracts::{SubmissionJudgedV1, SubmissionJudgmentRevokedV1};
use postgres::{GenericClient, Transaction};
use rand_core::{OsRng, RngCore};
use std::time::Duration;

use super::{score, Claim, Result, RunResult, Store};

const RANDOM_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Cryptographically random human-readable code used for study groups and contest teams.
pub fn generate_random_code(prefix: &str, len: usize) -> Result<String> {
    let mut bytes = vec![0u8; len];
    OsRng.try_fill_bytes(&mut bytes)?;
    let mut out = String::with_capacity(prefix.len() + len);
    out.push_str(prefix);
    for b in bytes {
        let idx = (b as usize) % RANDOM_CODE_ALPHABET.len();
        out.push(RANDOM_CODE_ALPHABET[idx] as char);
    }
    Ok(out)
}

/// Append-only cross-domain notification handoff.
///
/// Core, Worker, and Teaching NEVER write directly to `codenexus_v2_notifications`.
/// They append to `codenexus_v2_notification_outbox` inside their own transaction;
/// Community is the sole writer to `codenexus_v2_notifications` and drains the queue.
pub fn enqueue_notification_tx(
    client: &mut impl GenericClient,
    recipient_id: &str,
    kind: &str,
    title: &str,
    body: &str,
    link_hash: &str,
) -> Result<()> {
    if recipient_id.trim().is_empty() || title.trim().is_empty() {
        return Ok(());
    }
    let truncated_title: String = title.trim().chars().take(160).collect();
    let truncated_body: String = body.trim().chars().take(500).collect();
    client.execute(
        "INSERT INTO public.codenexus_v2_notification_outbox
             (recipient_id, kind, title, body, link_hash)
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &recipient_id,
            &kind,
            &truncated_title,
            &truncated_body,
            &link_hash,
        ],
    )?;
    Ok(())
}

impl Store {
    /// Snapshot of delivery progress for the two supported judge event types.
    pub fn judge_events_status(
        &mut self,
    ) -> Result<(i64, Option<Duration>, Option<std::time::SystemTime>)> {
        let row = self.client.query_one(
            "SELECT count(*) FILTER (WHERE published_at IS NULL),
                    date_part('epoch', clock_timestamp() - (min(created_at) FILTER (WHERE published_at IS NULL))),
                    max(published_at)
             FROM public.codenexus_v2_outbox
             WHERE event_type IN ($1, $2)",
            &[&SubmissionJudgedV1::EVENT_TYPE, &SubmissionJudgmentRevokedV1::EVENT_TYPE],
        )?;
        let pending: i64 = row.get(0);
        let oldest_seconds: Option<f64> = row.get(1);
        Ok((
            pending,
            oldest_seconds.map(Duration::from_secs_f64),
            row.get(2),
        ))
    }

    /// Delete a bounded number of acknowledged events older than the retention window.
    pub fn prune_judge_events(&mut self, retention_days: u32, limit: u16) -> Result<u64> {
        if retention_days == 0 || limit == 0 {
            return Err("retention days and prune batch size must be positive".into());
        }
        Ok(self.client.execute(
            "WITH expired AS MATERIALIZED (
                SELECT id FROM public.codenexus_v2_outbox
                WHERE event_type IN ($1, $2) AND published_at IS NOT NULL
                  AND published_at < clock_timestamp() - make_interval(days => $3)
                ORDER BY published_at, id LIMIT $4 FOR UPDATE SKIP LOCKED
             )
             DELETE FROM public.codenexus_v2_outbox o USING expired e WHERE o.id = e.id",
            &[
                &SubmissionJudgedV1::EVENT_TYPE,
                &SubmissionJudgmentRevokedV1::EVENT_TYPE,
                &i32::try_from(retention_days)?,
                &i64::from(limit),
            ],
        )?)
    }

    /// A single implicit transaction acknowledges every claimed event, including
    /// stale attempts. Collapse conflicts before UPSERT and lock keys in order.
    pub fn deliver_judge_events(&mut self, limit: u16) -> Result<u64> {
        if limit == 0 {
            return Err("event batch size must be positive".into());
        }
        Ok(self.client.execute(
            "WITH claimed AS MATERIALIZED (
                SELECT id, submission_id, attempt, event_type = $2 AS revoked, payload
                FROM public.codenexus_v2_outbox
                WHERE published_at IS NULL AND event_type IN ($1, $2)
                ORDER BY id LIMIT $3 FOR UPDATE SKIP LOCKED
             ), projected AS (
                INSERT INTO public.codenexus_v2_learning_judgments AS current
                    (submission_id, attempt, revoked, verdict, score_basis_points)
                SELECT DISTINCT ON (submission_id) submission_id, attempt, revoked,
                       CASE WHEN NOT revoked THEN payload->>'verdict' END,
                       CASE WHEN NOT revoked THEN (payload->>'score_basis_points')::smallint END
                FROM claimed ORDER BY submission_id, attempt DESC, revoked DESC
                ON CONFLICT (submission_id) DO UPDATE SET
                    attempt = excluded.attempt, revoked = excluded.revoked,
                    verdict = excluded.verdict, score_basis_points = excluded.score_basis_points
                WHERE (excluded.attempt, excluded.revoked) > (current.attempt, current.revoked)
             )
             UPDATE public.codenexus_v2_outbox o SET published_at = clock_timestamp()
             FROM claimed c WHERE o.id = c.id",
            &[
                &SubmissionJudgedV1::EVENT_TYPE,
                &SubmissionJudgmentRevokedV1::EVENT_TYPE,
                &i64::from(limit),
            ],
        )?)
    }

    /// Enqueue one page of historical judgments. Pass the returned cursor back
    /// until None, even when all events on a page already existed.
    pub fn backfill_judge_events(
        &mut self,
        after: Option<&str>,
        limit: u16,
    ) -> Result<(Option<String>, i64)> {
        if limit == 0 {
            return Err("event batch size must be positive".into());
        }
        let row = self.client.query_one(
            "WITH page AS MATERIALIZED (
                SELECT id, coalesce(judge_revision, revision) AS revision
                FROM public.codenexus_v2_submissions
                WHERE id > $1 OR $1 IS NULL ORDER BY id LIMIT $2
             ), inserted AS (
                INSERT INTO public.codenexus_v2_outbox (event_type, submission_id, attempt, payload)
                SELECT $3, p.id, t.attempt, jsonb_build_object(
                    'submission_id', p.id, 'attempt', t.attempt, 'revision', p.revision,
                    'verdict', t.result, 'score_basis_points', t.score_basis_points)
                FROM page p JOIN public.codenexus_v2_all_tasks t ON t.submission_id = p.id
                WHERE t.result IS NOT NULL ORDER BY p.id
                ON CONFLICT (event_type, submission_id, attempt) DO NOTHING RETURNING 1
             )
             SELECT (SELECT max(id) FROM page), count(*) FROM inserted",
            &[&after, &i64::from(limit), &SubmissionJudgedV1::EVENT_TYPE],
        )?;
        Ok((row.try_get(0)?, row.try_get(1)?))
    }
}

pub(super) fn record_judgment(
    tx: &mut Transaction<'_>,
    claim: &Claim,
    verdict: RunResult,
    partial: Option<i16>,
) -> Result<()> {
    let event = SubmissionJudgedV1 {
        submission_id: claim.submission_id.clone(),
        attempt: claim.attempt,
        revision: claim.revision.clone(),
        verdict,
        score_basis_points: partial
            .map(u16::try_from)
            .transpose()?
            .or_else(|| score(verdict)),
    };
    insert_event(
        tx,
        SubmissionJudgedV1::EVENT_TYPE,
        &event.submission_id,
        event.attempt,
        &event,
    )
}

pub(super) fn record_revocation(
    tx: &mut Transaction<'_>,
    submission_id: &str,
    attempt: i64,
) -> Result<()> {
    let event = SubmissionJudgmentRevokedV1 {
        submission_id: submission_id.to_owned(),
        attempt,
    };
    insert_event(
        tx,
        SubmissionJudgmentRevokedV1::EVENT_TYPE,
        submission_id,
        attempt,
        &event,
    )
}

fn insert_event(
    tx: &mut Transaction<'_>,
    event_type: &str,
    submission_id: &str,
    attempt: i64,
    event: &impl serde::Serialize,
) -> Result<()> {
    tx.execute(
        "INSERT INTO public.codenexus_v2_outbox (event_type, submission_id, attempt, payload)
         VALUES ($1, $2, $3, $4)",
        &[
            &event_type,
            &submission_id,
            &attempt,
            &serde_json::to_value(event)?,
        ],
    )?;
    Ok(())
}
