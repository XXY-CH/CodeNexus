//! Redis Streams outbox relay and projection consumer for `codenexus_teaching`.

use codenexus_contracts::{consumer_groups, streams, RowChangedV1};
use codenexus_core::runtime::{
    sync::{
        poll_stream_once, reclaim_stream_once, relay_domain_outbox_batch,
        relay_notification_outbox_batch, OutboxRelaySpec,
    },
    Result,
};
use codenexus_messaging::{StreamBus, StreamEntry};
use postgres::{Client, Transaction};

pub fn apply_teaching_event(tx: &mut Transaction<'_>, entry: &StreamEntry) -> Result<()> {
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
        "codenexus_v2_accounts" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_accounts WHERE id = $1::jsonb->>'id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_accounts (id, role, enabled)
                     SELECT id, role, COALESCE(enabled, true)
                     FROM jsonb_to_record($1) AS r(id text, role text, enabled boolean)
                     ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_school_admins" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_school_admins
                     WHERE school_id = $1::jsonb->>'school_id' AND teacher_id = $1::jsonb->>'teacher_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_school_admins (school_id, teacher_id)
                     VALUES ($1::jsonb->>'school_id', $1::jsonb->>'teacher_id') ON CONFLICT DO NOTHING",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_problem_versions" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_problem_versions
                     WHERE problem_id = $1::jsonb->>'problem_id' AND revision = $1::jsonb->>'revision'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_problem_versions (problem_id, revision)
                     VALUES ($1::jsonb->>'problem_id', $1::jsonb->>'revision') ON CONFLICT DO NOTHING",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_problem_authors" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_problem_authors WHERE problem_id = $1::jsonb->>'problem_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_problem_authors (problem_id, teacher_id)
                     VALUES ($1::jsonb->>'problem_id', $1::jsonb->>'teacher_id')
                     ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_problem_statements" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_problem_statements
                     WHERE problem_id = $1::jsonb->>'problem_id' AND revision = $1::jsonb->>'revision'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_problem_statements
                         (problem_id, revision, public_at, publication_order)
                     SELECT problem_id, revision, public_at, COALESCE(publication_order, 0)
                     FROM jsonb_to_record($1) AS r(
                         problem_id text, revision text, public_at timestamptz, publication_order bigint
                     )
                     ON CONFLICT (problem_id, revision) DO UPDATE SET
                         public_at = EXCLUDED.public_at,
                         publication_order = EXCLUDED.publication_order",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_public_catalog" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_public_catalog WHERE problem_id = $1::jsonb->>'problem_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_public_catalog (problem_id, revision)
                     VALUES ($1::jsonb->>'problem_id', $1::jsonb->>'revision')
                     ON CONFLICT (problem_id) DO UPDATE SET revision = EXCLUDED.revision",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_legacy_problem_grants" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_legacy_problem_grants
                     WHERE problem_id = $1::jsonb->>'problem_id' AND revision = $1::jsonb->>'revision' AND teacher_id = $1::jsonb->>'teacher_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_legacy_problem_grants (problem_id, revision, teacher_id)
                     VALUES ($1::jsonb->>'problem_id', $1::jsonb->>'revision', $1::jsonb->>'teacher_id') ON CONFLICT DO NOTHING",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_submissions" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_teaching_proj_submissions WHERE id = $1::jsonb->>'id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_teaching_proj_submissions
                         (id, learner_id, problem_id, revision, language, class_id, assignment_id, received_at, created_at_ts)
                     SELECT id, learner_id, problem_id, COALESCE(revision, ''), COALESCE(language, 'python3'),
                            class_id, assignment_id, received_at, COALESCE(created_at_ts, clock_timestamp())
                     FROM jsonb_to_record($1) AS r(
                         id text, learner_id text, problem_id text, revision text, language text,
                         class_id text, assignment_id text, received_at bigint, created_at_ts timestamptz
                     )
                     ON CONFLICT (id) DO UPDATE SET
                         learner_id = EXCLUDED.learner_id, problem_id = EXCLUDED.problem_id,
                         revision = EXCLUDED.revision, language = EXCLUDED.language,
                         class_id = EXCLUDED.class_id, assignment_id = EXCLUDED.assignment_id,
                         received_at = EXCLUDED.received_at, created_at_ts = EXCLUDED.created_at_ts",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_tasks" | "codenexus_v2_cpp_tasks" => {
            if !is_delete {
                tx.execute(
                    "UPDATE public.codenexus_v2_teaching_proj_submissions
                     SET result = NULLIF($1::jsonb->'result', 'null'::jsonb),
                         partial_score = ($1::jsonb->>'partial_score')::smallint
                     WHERE id = $1::jsonb->>'submission_id'",
                    &[data],
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn teaching_sync_step(
    client: &mut Client,
    bus: &mut StreamBus,
    consumer: &str,
    batch_size: u16,
    reclaim: bool,
) -> Result<u64> {
    let mut total = 0u64;
    total += relay_domain_outbox_batch(
        client,
        bus,
        &OutboxRelaySpec {
            outbox_table: "codenexus_v2_teaching_outbox",
            source_prefix: "teaching",
        },
        batch_size,
    )?;
    total += relay_notification_outbox_batch(
        client,
        bus,
        "codenexus_v2_teaching_notification_outbox",
        "teaching",
        batch_size,
    )?;
    let count = usize::from(batch_size);
    total += poll_stream_once(
        client,
        bus,
        streams::CORE,
        consumer_groups::TEACHING,
        consumer,
        "codenexus_v2_teaching_consumed_events",
        count,
        0,
        apply_teaching_event,
    )?;
    if reclaim {
        total += reclaim_stream_once(
            client,
            bus,
            streams::CORE,
            consumer_groups::TEACHING,
            consumer,
            "codenexus_v2_teaching_consumed_events",
            count,
            apply_teaching_event,
        )?;
    }
    Ok(total)
}
