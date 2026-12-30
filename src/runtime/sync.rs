//! Transactional Outbox -> Redis Streams relay and idempotent Consumer Group runner.
//!
//! Every logical domain database owns its own local outbox and consumed-event
//! deduplication table. Services connect ONLY to their own domain database plus
//! Redis (`CODENEXUS_REDIS_URL`). If Redis goes down, business writes continue
//! committing to PostgreSQL and automatically drain once Redis recovers.

use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use codenexus_contracts::{
    consumer_groups, streams, NotificationRequestedV1, RowChangedV1, SubmissionJudgedV1,
    SubmissionJudgmentRevokedV1,
};
use codenexus_messaging::{redact_redis_url, validate_redis_url, StreamBus, StreamEntry};
use postgres::{Client, Transaction};
use serde_json::Value;

use super::{store::connect_postgres, Result};

const AUTOCLAIM_INTERVAL: Duration = Duration::from_secs(5);
const AUTOCLAIM_MIN_IDLE_MS: u64 = 15_000;

pub fn redis_url_from_env() -> Result<Option<String>> {
    match std::env::var("CODENEXUS_REDIS_URL") {
        Ok(url) if !url.trim().is_empty() => {
            let trimmed = url.trim().to_owned();
            validate_redis_url(&trimmed)?;
            Ok(Some(trimmed))
        }
        _ => Ok(None),
    }
}

#[derive(Clone, Copy)]
pub struct OutboxRelaySpec {
    pub outbox_table: &'static str,
    pub source_prefix: &'static str,
}

/// Claim unpublished rows from a domain outbox, `XADD` them into Redis Streams,
/// and mark `published_at = clock_timestamp()` only if all publishes succeed.
pub fn relay_domain_outbox_batch(
    client: &mut Client,
    bus: &mut StreamBus,
    spec: &OutboxRelaySpec,
    limit: u16,
) -> Result<u64> {
    if limit == 0 {
        return Ok(0);
    }
    let table_exists: bool = client
        .query_one(
            "SELECT to_regclass($1) IS NOT NULL",
            &[&format!("public.{}", spec.outbox_table)],
        )?
        .get(0);
    if !table_exists {
        return Ok(0);
    }
    let mut tx = client.transaction()?;
    let select_sql = format!(
        "SELECT id, stream_name, event_type, payload
         FROM public.{}
         WHERE published_at IS NULL
         ORDER BY id ASC
         LIMIT $1
         FOR UPDATE SKIP LOCKED",
        spec.outbox_table
    );
    let rows = tx.query(&select_sql, &[&i64::from(limit)])?;
    if rows.is_empty() {
        tx.commit()?;
        return Ok(0);
    }
    let mut published_ids: Vec<i64> = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: i64 = row.get(0);
        let stream_name: &str = row.get(1);
        let event_type: &str = row.get(2);
        let payload: Value = row.get(3);
        let event_id = format!("{}:{id}", spec.source_prefix);
        bus.publish(stream_name, &event_id, event_type, &payload)?;
        published_ids.push(id);
    }
    let update_sql = format!(
        "UPDATE public.{} SET published_at = clock_timestamp() WHERE id = ANY($1)",
        spec.outbox_table
    );
    let count = tx.execute(&update_sql, &[&published_ids])?;
    tx.commit()?;
    Ok(count)
}

/// Relay queued cross-domain notifications from a domain's notification outbox
/// (`codenexus_v2_notification_outbox` or `codenexus_v2_teaching_notification_outbox`)
/// into `codenexus:events:notifications` and delete only after Redis `XADD` succeeds.
pub fn relay_notification_outbox_batch(
    client: &mut Client,
    bus: &mut StreamBus,
    table: &str,
    source_prefix: &str,
    limit: u16,
) -> Result<u64> {
    if limit == 0 {
        return Ok(0);
    }
    let table_exists: bool = client
        .query_one(
            "SELECT to_regclass($1) IS NOT NULL",
            &[&format!("public.{table}")],
        )?
        .get(0);
    if !table_exists {
        return Ok(0);
    }
    let mut tx = client.transaction()?;
    let select_sql = format!(
        "SELECT id, recipient_id, kind, title, body, link_hash, created_at
         FROM public.{table}
         ORDER BY id ASC
         LIMIT $1
         FOR UPDATE SKIP LOCKED"
    );
    let rows = tx.query(&select_sql, &[&i64::from(limit)])?;
    if rows.is_empty() {
        tx.commit()?;
        return Ok(0);
    }
    let mut deleted_ids: Vec<i64> = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: i64 = row.get(0);
        let notif = NotificationRequestedV1 {
            id,
            recipient_id: row.get(1),
            kind: row.get(2),
            title: row.get(3),
            body: row.get(4),
            link_hash: row.get(5),
            created_at: row.get(6),
        };
        let event_id = format!("notif:{source_prefix}:{id}");
        let payload = serde_json::to_value(&notif)?;
        bus.publish(
            streams::NOTIFICATIONS,
            &event_id,
            NotificationRequestedV1::EVENT_TYPE,
            &payload,
        )?;
        deleted_ids.push(id);
    }
    let delete_sql = format!("DELETE FROM public.{table} WHERE id = ANY($1)");
    let count = tx.execute(&delete_sql, &[&deleted_ids])?;
    tx.commit()?;
    Ok(count)
}

/// Relay Core judge events (`submission.judged.v1` / `submission.judgment_revoked.v1`)
/// from `codenexus_v2_outbox` into `codenexus:events:judge`.
pub fn relay_judge_outbox_batch(
    client: &mut Client,
    bus: &mut StreamBus,
    limit: u16,
) -> Result<u64> {
    if limit == 0 {
        return Ok(0);
    }
    let mut tx = client.transaction()?;
    let rows = tx.query(
        "SELECT id, event_type, payload
         FROM public.codenexus_v2_outbox
         WHERE published_at IS NULL
           AND event_type IN ($1, $2)
         ORDER BY id ASC
         LIMIT $3
         FOR UPDATE SKIP LOCKED",
        &[
            &SubmissionJudgedV1::EVENT_TYPE,
            &SubmissionJudgmentRevokedV1::EVENT_TYPE,
            &i64::from(limit),
        ],
    )?;
    if rows.is_empty() {
        tx.commit()?;
        return Ok(0);
    }
    let mut published_ids: Vec<i64> = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: i64 = row.get(0);
        let event_type: &str = row.get(1);
        let payload: Value = row.get(2);
        let event_id = format!("judge:{id}");
        bus.publish(streams::JUDGE, &event_id, event_type, &payload)?;
        published_ids.push(id);
    }
    let count = tx.execute(
        "UPDATE public.codenexus_v2_outbox
         SET published_at = clock_timestamp()
         WHERE id = ANY($1)",
        &[&published_ids],
    )?;
    tx.commit()?;
    Ok(count)
}

/// Consume new or reclaimed entries from a Redis Stream consumer group,
/// applying each entry idempotently inside a local PostgreSQL transaction
/// guarded by `public.<consumed_table>(event_id PRIMARY KEY)`, and `XACK`
/// only after PostgreSQL commits.
#[allow(clippy::too_many_arguments)]
pub fn consume_stream_entries<F>(
    client: &mut Client,
    bus: &mut StreamBus,
    stream: &str,
    group: &str,
    consumed_table: &str,
    entries: &[StreamEntry],
    mut apply: F,
) -> Result<u64>
where
    F: FnMut(&mut Transaction<'_>, &StreamEntry) -> Result<()>,
{
    if entries.is_empty() {
        return Ok(0);
    }
    let dedup_sql = format!(
        "INSERT INTO public.{consumed_table} (event_id, stream_name, event_type)
         VALUES ($1, $2, $3)
         ON CONFLICT (event_id) DO NOTHING"
    );
    let mut ack_ids: Vec<&str> = Vec::with_capacity(entries.len());
    let mut applied = 0u64;
    for entry in entries {
        let mut tx = client.transaction()?;
        let inserted = tx.execute(&dedup_sql, &[&entry.event_id, &stream, &entry.event_type])?;
        if inserted == 1 {
            apply(&mut tx, entry)?;
            applied += 1;
        }
        tx.commit()?;
        ack_ids.push(entry.stream_id.as_str());
    }
    bus.ack(stream, group, &ack_ids)?;
    Ok(applied)
}

#[allow(clippy::too_many_arguments)]
pub fn poll_stream_once<F>(
    client: &mut Client,
    bus: &mut StreamBus,
    stream: &str,
    group: &str,
    consumer: &str,
    consumed_table: &str,
    count: usize,
    block_ms: usize,
    mut apply: F,
) -> Result<u64>
where
    F: FnMut(&mut Transaction<'_>, &StreamEntry) -> Result<()>,
{
    bus.ensure_group(stream, group)?;
    let entries = bus.read_group(stream, group, consumer, count, block_ms)?;
    consume_stream_entries(
        client,
        bus,
        stream,
        group,
        consumed_table,
        &entries,
        &mut apply,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn reclaim_stream_once<F>(
    client: &mut Client,
    bus: &mut StreamBus,
    stream: &str,
    group: &str,
    consumer: &str,
    consumed_table: &str,
    count: usize,
    mut apply: F,
) -> Result<u64>
where
    F: FnMut(&mut Transaction<'_>, &StreamEntry) -> Result<()>,
{
    bus.ensure_group(stream, group)?;
    let entries = bus.autoclaim(stream, group, consumer, AUTOCLAIM_MIN_IDLE_MS, count)?;
    consume_stream_entries(
        client,
        bus,
        stream,
        group,
        consumed_table,
        &entries,
        &mut apply,
    )
}

/// Apply incoming Teaching & Community CDC events into `codenexus_core`'s
/// local projection tables (`codenexus_v2_core_proj_*`).
pub fn apply_core_projection_event(tx: &mut Transaction<'_>, entry: &StreamEntry) -> Result<()> {
    if entry.event_type != RowChangedV1::EVENT_TYPE {
        return Ok(());
    }
    let change: RowChangedV1 = serde_json::from_value(entry.payload.clone())?;
    let is_delete = change.op.eq_ignore_ascii_case("DELETE");
    let data = if is_delete {
        change.old.as_ref()
    } else {
        change.row.as_ref()
    };
    let Some(data) = data else {
        return Ok(());
    };
    match change.table.as_str() {
        "codenexus_v2_announcements" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_announcements WHERE id = ($1::jsonb->>'id')::bigint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_announcements
                         (id, scope_kind, scope_id, title, body, severity, active, created_by, created_at)
                     SELECT id, COALESCE(scope_kind, 'site'), COALESCE(scope_id, ''), title, body,
                            COALESCE(severity, 'info'), COALESCE(active, true), created_by, created_at
                     FROM jsonb_to_record($1) AS r(
                         id bigint, scope_kind text, scope_id text, title text, body text,
                         severity text, active boolean, created_by text, created_at bigint
                     )
                     ON CONFLICT (id) DO UPDATE SET
                         scope_kind = EXCLUDED.scope_kind,
                         scope_id = EXCLUDED.scope_id,
                         title = EXCLUDED.title,
                         body = EXCLUDED.body,
                         severity = EXCLUDED.severity,
                         active = EXCLUDED.active,
                         created_by = EXCLUDED.created_by,
                         created_at = EXCLUDED.created_at",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_content_reports" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_content_reports WHERE id = ($1::jsonb->>'id')::bigint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_content_reports
                         (id, target_kind, target_id, reporter_id, reason, status,
                          handled_by, action_taken, created_at, resolved_at)
                     SELECT id, target_kind, target_id, reporter_id, reason, status,
                            handled_by, COALESCE(action_taken, ''), created_at, resolved_at
                     FROM jsonb_to_record($1) AS r(
                         id bigint, target_kind text, target_id bigint, reporter_id text,
                         reason text, status text, handled_by text, action_taken text,
                         created_at bigint, resolved_at bigint
                     )
                     ON CONFLICT (id) DO UPDATE SET
                         status = EXCLUDED.status,
                         handled_by = EXCLUDED.handled_by,
                         action_taken = EXCLUDED.action_taken,
                         resolved_at = EXCLUDED.resolved_at",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_school_rosters" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_school_rosters
                     WHERE school_id = $1::jsonb->>'school_id'
                       AND academic_year = ($1::jsonb->>'academic_year')::bigint
                       AND grade = ($1::jsonb->>'grade')::smallint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_school_rosters
                         (school_id, academic_year, grade, publication, classes)
                     SELECT school_id, academic_year, grade, publication, classes
                     FROM jsonb_to_record($1) AS r(
                         school_id text, academic_year bigint, grade smallint,
                         publication text, classes jsonb
                     )
                     ON CONFLICT (school_id, academic_year, grade) DO UPDATE SET
                         publication = EXCLUDED.publication,
                         classes = EXCLUDED.classes",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_homework" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_homework
                     WHERE class_id = $1::jsonb->>'class_id' AND homework_id = $1::jsonb->>'homework_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_homework
                         (class_id, homework_id, creator_id, definition, students, teachers, target_tiers)
                     SELECT class_id, homework_id, creator_id, definition, students, teachers, target_tiers
                     FROM jsonb_to_record($1) AS r(
                         class_id text, homework_id text, creator_id text, definition jsonb,
                         students text[], teachers text[], target_tiers text[]
                     )
                     ON CONFLICT (class_id, homework_id) DO UPDATE SET
                         definition = EXCLUDED.definition,
                         students = EXCLUDED.students,
                         teachers = EXCLUDED.teachers,
                         target_tiers = EXCLUDED.target_tiers",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_assignments" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_assignments
                     WHERE class_id = $1::jsonb->>'class_id' AND assignment_id = $1::jsonb->>'assignment_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_assignments
                         (class_id, assignment_id, problem_id, revision, deadline, students, teachers,
                          homework_id, homework_position, allow_late, target_tiers)
                     SELECT class_id, assignment_id, problem_id, revision, deadline, students, teachers,
                            homework_id, homework_position, COALESCE(allow_late, true), target_tiers
                     FROM jsonb_to_record($1) AS r(
                         class_id text, assignment_id text, problem_id text, revision text,
                         deadline bigint, students text[], teachers text[],
                         homework_id text, homework_position smallint, allow_late boolean,
                         target_tiers text[]
                     )
                     ON CONFLICT (class_id, assignment_id) DO UPDATE SET
                         problem_id = EXCLUDED.problem_id,
                         revision = EXCLUDED.revision,
                         deadline = EXCLUDED.deadline,
                         students = EXCLUDED.students,
                         teachers = EXCLUDED.teachers,
                         homework_id = EXCLUDED.homework_id,
                         homework_position = EXCLUDED.homework_position,
                         allow_late = EXCLUDED.allow_late,
                         target_tiers = EXCLUDED.target_tiers",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_assignment_extensions" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_assignment_extensions
                     WHERE class_id = $1::jsonb->>'class_id'
                       AND assignment_id = $1::jsonb->>'assignment_id'
                       AND learner_id = $1::jsonb->>'learner_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_assignment_extensions
                         (class_id, assignment_id, learner_id, extended_deadline, reason, granted_by, granted_at)
                     SELECT class_id, assignment_id, learner_id, extended_deadline,
                            COALESCE(reason, ''), granted_by, granted_at
                     FROM jsonb_to_record($1) AS r(
                         class_id text, assignment_id text, learner_id text,
                         extended_deadline bigint, reason text, granted_by text, granted_at bigint
                     )
                     ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                         extended_deadline = EXCLUDED.extended_deadline,
                         reason = EXCLUDED.reason,
                         granted_by = EXCLUDED.granted_by,
                         granted_at = EXCLUDED.granted_at",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_assignment_revisions" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_assignment_revisions
                     WHERE class_id = $1::jsonb->>'class_id'
                       AND assignment_id = $1::jsonb->>'assignment_id'
                       AND learner_id = $1::jsonb->>'learner_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_assignment_revisions
                         (class_id, assignment_id, learner_id, status, teacher_note,
                          revision_submission_id, requested_by, requested_at,
                          submitted_at, reviewed_by, reviewed_at, opened_at_ts)
                     SELECT class_id, assignment_id, learner_id, status, COALESCE(teacher_note, ''),
                            revision_submission_id, requested_by, requested_at,
                            submitted_at, reviewed_by, reviewed_at,
                            COALESCE(opened_at_ts, clock_timestamp())
                     FROM jsonb_to_record($1) AS r(
                         class_id text, assignment_id text, learner_id text, status text,
                         teacher_note text, revision_submission_id text, requested_by text,
                         requested_at bigint, submitted_at bigint, reviewed_by text,
                         reviewed_at bigint, opened_at_ts timestamptz
                     )
                     ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                         status = EXCLUDED.status,
                         teacher_note = EXCLUDED.teacher_note,
                         revision_submission_id = EXCLUDED.revision_submission_id,
                         requested_by = EXCLUDED.requested_by,
                         requested_at = EXCLUDED.requested_at,
                         submitted_at = EXCLUDED.submitted_at,
                         reviewed_by = EXCLUDED.reviewed_by,
                         reviewed_at = EXCLUDED.reviewed_at,
                         opened_at_ts = EXCLUDED.opened_at_ts",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_grade_appeals" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_grade_appeals WHERE id = ($1::jsonb->>'id')::bigint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_grade_appeals
                         (id, class_id, assignment_id, learner_id, submission_id, reason, status,
                          override_score_bp, teacher_reply, handled_by, created_at, resolved_at)
                     SELECT id, class_id, assignment_id, learner_id, submission_id, reason, status,
                            override_score_bp, COALESCE(teacher_reply, ''), handled_by, created_at, resolved_at
                     FROM jsonb_to_record($1) AS r(
                         id bigint, class_id text, assignment_id text, learner_id text,
                         submission_id text, reason text, status text, override_score_bp integer,
                         teacher_reply text, handled_by text, created_at bigint, resolved_at bigint
                     )
                     ON CONFLICT (id) DO UPDATE SET
                         status = EXCLUDED.status,
                         override_score_bp = EXCLUDED.override_score_bp,
                         teacher_reply = EXCLUDED.teacher_reply,
                         handled_by = EXCLUDED.handled_by,
                         resolved_at = EXCLUDED.resolved_at",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_class_tiers" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_core_proj_class_tiers
                     WHERE class_id = $1::jsonb->>'class_id' AND learner_id = $1::jsonb->>'learner_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_core_proj_class_tiers
                         (class_id, learner_id, tier, updated_by, updated_at)
                     SELECT class_id, learner_id, tier, updated_by, updated_at
                     FROM jsonb_to_record($1) AS r(
                         class_id text, learner_id text, tier text, updated_by text, updated_at bigint
                     )
                     ON CONFLICT (class_id, learner_id) DO UPDATE SET
                         tier = EXCLUDED.tier,
                         updated_by = EXCLUDED.updated_by,
                         updated_at = EXCLUDED.updated_at",
                    &[data],
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Run one full Core relay + projection consume cycle (used by `codenexus-events`
/// and by `codenexus-web`'s background sync thread when `CODENEXUS_REDIS_URL` is set).
pub fn core_sync_step(
    client: &mut Client,
    bus: &mut StreamBus,
    consumer: &str,
    batch_size: u16,
    reclaim: bool,
) -> Result<u64> {
    let mut total = 0u64;
    total += relay_judge_outbox_batch(client, bus, batch_size)?;
    // Relay Core's notification outbox into Redis Streams when running in isolated 4-DB mode
    // (where `codenexus_v2_notifications` does not live in Core DB) or explicitly requested.
    let local_notifications_present: bool = client
        .query_one(
            "SELECT to_regclass('public.codenexus_v2_notifications') IS NOT NULL",
            &[],
        )?
        .get(0);
    if !local_notifications_present
        || std::env::var("CODENEXUS_RELAY_NOTIFICATIONS").as_deref() == Ok("1")
    {
        total += relay_notification_outbox_batch(
            client,
            bus,
            "codenexus_v2_notification_outbox",
            "core",
            batch_size,
        )?;
    }
    total += relay_domain_outbox_batch(
        client,
        bus,
        &OutboxRelaySpec {
            outbox_table: "codenexus_v2_domain_outbox",
            source_prefix: "core",
        },
        batch_size,
    )?;
    let count = usize::from(batch_size);
    for stream in [streams::TEACHING, streams::COMMUNITY] {
        let mut stream_applied = poll_stream_once(
            client,
            bus,
            stream,
            consumer_groups::CORE,
            consumer,
            "codenexus_v2_core_consumed_events",
            count,
            0,
            apply_core_projection_event,
        )?;
        if reclaim {
            stream_applied += reclaim_stream_once(
                client,
                bus,
                stream,
                consumer_groups::CORE,
                consumer,
                "codenexus_v2_core_consumed_events",
                count,
                apply_core_projection_event,
            )?;
        }
        if stream == streams::COMMUNITY && stream_applied > 0 {
            bus.del_key("codenexus:cache:announcements");
        }
        total += stream_applied;
    }
    Ok(total)
}

/// Spawn a resilient background sync thread for a domain service.
/// Never crashes the process if Redis or the DB briefly drops; automatically
/// reconnects with bounded backoff (100ms..1500ms) and drains cleanly on recovery.
pub fn spawn_domain_sync_thread<F>(
    name: &'static str,
    db_url: String,
    redis_url: String,
    mut step: F,
) -> Result<mpsc::Sender<()>>
where
    F: FnMut(&mut Client, &mut StreamBus, bool) -> Result<u64> + Send + 'static,
{
    let (stop_tx, stop_rx) = mpsc::channel();
    thread::Builder::new()
        .name(format!("sync-{name}"))
        .spawn(move || {
            let mut db: Option<Client> = None;
            let mut bus = match StreamBus::open_lazy(&redis_url) {
                Ok(b) => b,
                Err(err) => {
                    tracing::error!(service = name, error = %redact_redis_url(&err.to_string()), "invalid redis url for sync thread");
                    return;
                }
            };
            let mut last_reclaim = Instant::now();
            let mut backoff_ms = 50u64;
            while stop_rx.try_recv().is_err() {
                let conn = match db.as_mut() {
                    Some(c) => c,
                    None => match connect_postgres(&db_url) {
                        Ok(c) => db.insert(c),
                        Err(err) => {
                            tracing::debug!(service = name, error = %err, "sync thread waiting for postgres");
                            if stop_rx.recv_timeout(Duration::from_millis(backoff_ms)).is_ok() {
                                break;
                            }
                            backoff_ms = (backoff_ms * 2).min(1500);
                            continue;
                        }
                    },
                };
                let reclaim = last_reclaim.elapsed() >= AUTOCLAIM_INTERVAL;
                if reclaim {
                    last_reclaim = Instant::now();
                }
                match step(conn, &mut bus, reclaim) {
                    Ok(processed) => {
                        backoff_ms = 50;
                        if processed == 0
                            && stop_rx.recv_timeout(Duration::from_millis(40)).is_ok()
                        {
                            break;
                        }
                    }
                    Err(err) => {
                        if err.is::<postgres::Error>() || err.is::<std::io::Error>() {
                            db = None;
                        }
                        tracing::debug!(
                            service = name,
                            error = %redact_redis_url(&format!("{err:?}")),
                            "sync step deferred (will retry when broker/DB recovers)"
                        );
                        if stop_rx.recv_timeout(Duration::from_millis(backoff_ms)).is_ok() {
                            break;
                        }
                        backoff_ms = (backoff_ms * 2).min(1500);
                    }
                }
            }
        })?;
    Ok(stop_tx)
}
