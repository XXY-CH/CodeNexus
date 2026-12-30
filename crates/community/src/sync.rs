//! Redis Streams outbox relay and projection consumer for `codenexus_community`.

use codenexus_contracts::{consumer_groups, streams, NotificationRequestedV1, RowChangedV1};
use codenexus_core::runtime::{
    sync::{poll_stream_once, reclaim_stream_once, relay_domain_outbox_batch, OutboxRelaySpec},
    Result,
};
use codenexus_messaging::{StreamBus, StreamEntry};
use postgres::{Client, Transaction};

pub fn apply_community_event(tx: &mut Transaction<'_>, entry: &StreamEntry) -> Result<()> {
    if entry.event_type == NotificationRequestedV1::EVENT_TYPE {
        let notif: NotificationRequestedV1 = serde_json::from_value(entry.payload.clone())?;
        tx.execute(
            "INSERT INTO public.codenexus_v2_notifications
                 (recipient_id, kind, title, body, link_hash, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                &notif.recipient_id,
                &notif.kind,
                &notif.title,
                &notif.body,
                &notif.link_hash,
                &notif.created_at,
            ],
        )?;
        return Ok(());
    }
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
                    "DELETE FROM public.codenexus_v2_community_proj_accounts WHERE id = $1::jsonb->>'id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_accounts (id, role, enabled)
                     SELECT id, role, COALESCE(enabled, true)
                     FROM jsonb_to_record($1) AS r(id text, role text, enabled boolean)
                     ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_practice_ranking_names" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_ranking_names WHERE account_id = $1::jsonb->>'account_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_ranking_names (account_id, display_name)
                     SELECT account_id, display_name
                     FROM jsonb_to_record($1) AS r(account_id text, display_name text)
                     ON CONFLICT (account_id) DO UPDATE SET display_name = EXCLUDED.display_name",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_site_operators" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_site_operators WHERE teacher_id = $1::jsonb->>'teacher_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_site_operators (teacher_id)
                     VALUES ($1::jsonb->>'teacher_id') ON CONFLICT DO NOTHING",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_school_admins" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_school_admins
                     WHERE school_id = $1::jsonb->>'school_id' AND teacher_id = $1::jsonb->>'teacher_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_school_admins (school_id, teacher_id)
                     VALUES ($1::jsonb->>'school_id', $1::jsonb->>'teacher_id') ON CONFLICT DO NOTHING",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_school_rosters" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_school_rosters
                     WHERE school_id = $1::jsonb->>'school_id'
                       AND academic_year = ($1::jsonb->>'academic_year')::bigint
                       AND grade = ($1::jsonb->>'grade')::smallint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_school_rosters
                         (school_id, academic_year, grade, publication, classes)
                     SELECT school_id, academic_year, grade, publication, classes
                     FROM jsonb_to_record($1) AS r(
                         school_id text, academic_year bigint, grade smallint,
                         publication text, classes jsonb
                     )
                     ON CONFLICT (school_id, academic_year, grade) DO UPDATE SET
                         publication = EXCLUDED.publication, classes = EXCLUDED.classes",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_public_catalog" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_public_catalog WHERE problem_id = $1::jsonb->>'problem_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_public_catalog
                         (problem_id, revision, title, difficulty, tags)
                     SELECT problem_id, revision, title, difficulty, COALESCE(tags, '{}')
                     FROM jsonb_to_record($1) AS r(
                         problem_id text, revision text, title text, difficulty text, tags text[]
                     )
                     ON CONFLICT (problem_id) DO UPDATE SET
                         revision = EXCLUDED.revision, title = EXCLUDED.title,
                         difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_problem_authors" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_problem_authors WHERE problem_id = $1::jsonb->>'problem_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_problem_authors (problem_id, teacher_id)
                     VALUES ($1::jsonb->>'problem_id', $1::jsonb->>'teacher_id')
                     ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_problem_statements" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_problem_statements
                     WHERE problem_id = $1::jsonb->>'problem_id' AND revision = $1::jsonb->>'revision'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_problem_statements
                         (problem_id, revision, title, difficulty, tags, public_at, publication_order)
                     SELECT problem_id, revision, title, difficulty, COALESCE(tags, '{}'),
                            public_at, COALESCE(publication_order, 0)
                     FROM jsonb_to_record($1) AS r(
                         problem_id text, revision text, title text, difficulty text,
                         tags text[], public_at timestamptz, publication_order bigint
                     )
                     ON CONFLICT (problem_id, revision) DO UPDATE SET
                         title = EXCLUDED.title, difficulty = EXCLUDED.difficulty,
                         tags = EXCLUDED.tags, public_at = EXCLUDED.public_at,
                         publication_order = EXCLUDED.publication_order",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_submissions" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_submissions WHERE id = $1::jsonb->>'id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_submissions
                         (id, learner_id, problem_id, language, class_id, contest_id, received_at)
                     SELECT id, learner_id, problem_id, COALESCE(language, 'python3'),
                            class_id, contest_id, received_at
                     FROM jsonb_to_record($1) AS r(
                         id text, learner_id text, problem_id text, language text,
                         class_id text, contest_id text, received_at bigint
                     )
                     ON CONFLICT (id) DO UPDATE SET
                         learner_id = EXCLUDED.learner_id, problem_id = EXCLUDED.problem_id,
                         language = EXCLUDED.language, class_id = EXCLUDED.class_id,
                         contest_id = EXCLUDED.contest_id, received_at = EXCLUDED.received_at",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_tasks" | "codenexus_v2_cpp_tasks" => {
            if !is_delete {
                tx.execute(
                    "UPDATE public.codenexus_v2_community_proj_submissions
                     SET result = NULLIF($1::jsonb->'result', 'null'::jsonb),
                         score_basis_points = CASE
                             WHEN ($1::jsonb->'result') IS NULL OR ($1::jsonb->'result') = 'null'::jsonb OR ($1::jsonb->'result') = '\"system_error\"'::jsonb THEN NULL
                             WHEN ($1::jsonb->'result') = '\"accepted\"'::jsonb THEN 10000
                             ELSE COALESCE(($1::jsonb->>'partial_score')::int, 0)
                         END
                     WHERE id = $1::jsonb->>'submission_id'",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_legacy_receipts" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_legacy_receipts
                     WHERE instance = $1::jsonb->>'instance' AND source_id = ($1::jsonb->>'source_id')::bigint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_legacy_receipts
                         (instance, source_id, owner, problem_id, confirmed_public_ac)
                     SELECT instance, source_id, owner, problem_id, COALESCE(confirmed_public_ac, false)
                     FROM jsonb_to_record($1) AS r(
                         instance text, source_id bigint, owner text, problem_id text, confirmed_public_ac boolean
                     )
                     ON CONFLICT (instance, source_id) DO UPDATE SET
                         confirmed_public_ac = EXCLUDED.confirmed_public_ac",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_contests" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_contests WHERE contest_id = $1::jsonb->>'contest_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_contests (contest_id, title)
                     VALUES ($1::jsonb->>'contest_id', $1::jsonb->>'title')
                     ON CONFLICT (contest_id) DO UPDATE SET title = EXCLUDED.title",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_contest_rating_history" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_community_proj_contest_rating_history
                     WHERE contest_id = $1::jsonb->>'contest_id' AND account_id = $1::jsonb->>'account_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_community_proj_contest_rating_history
                         (contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at)
                     SELECT contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at
                     FROM jsonb_to_record($1) AS r(
                         contest_id text, account_id text, rank bigint, rating_before int,
                         rating_after int, delta int, performance int, settled_at bigint
                     )
                     ON CONFLICT (contest_id, account_id) DO UPDATE SET
                         rank = EXCLUDED.rank, rating_before = EXCLUDED.rating_before,
                         rating_after = EXCLUDED.rating_after, delta = EXCLUDED.delta,
                         performance = EXCLUDED.performance, settled_at = EXCLUDED.settled_at",
                    &[data],
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn community_sync_step(
    client: &mut Client,
    bus: &mut StreamBus,
    consumer: &str,
    batch_size: u16,
    reclaim: bool,
) -> Result<u64> {
    let mut total = relay_domain_outbox_batch(
        client,
        bus,
        &OutboxRelaySpec {
            outbox_table: "codenexus_v2_community_outbox",
            source_prefix: "community",
        },
        batch_size,
    )?;
    let count = usize::from(batch_size);
    for stream in [streams::NOTIFICATIONS, streams::CORE, streams::TEACHING] {
        total += poll_stream_once(
            client,
            bus,
            stream,
            consumer_groups::COMMUNITY,
            consumer,
            "codenexus_v2_community_consumed_events",
            count,
            0,
            apply_community_event,
        )?;
        if reclaim {
            total += reclaim_stream_once(
                client,
                bus,
                stream,
                consumer_groups::COMMUNITY,
                consumer,
                "codenexus_v2_community_consumed_events",
                count,
                apply_community_event,
            )?;
        }
    }
    Ok(total)
}
