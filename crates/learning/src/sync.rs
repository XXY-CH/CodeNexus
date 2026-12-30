//! Redis Streams projection & judge-event consumer for `codenexus_learning`.

use codenexus_contracts::{
    consumer_groups, streams, RowChangedV1, SubmissionJudgedV1, SubmissionJudgmentRevokedV1,
};
use codenexus_core::runtime::{
    sync::{poll_stream_once, reclaim_stream_once},
    Result,
};
use codenexus_messaging::{StreamBus, StreamEntry};
use postgres::{Client, Transaction};

pub fn apply_learning_event(tx: &mut Transaction<'_>, entry: &StreamEntry) -> Result<()> {
    match entry.event_type.as_str() {
        SubmissionJudgedV1::EVENT_TYPE => {
            let ev: SubmissionJudgedV1 = serde_json::from_value(entry.payload.clone())?;
            let verdict = serde_json::to_value(ev.verdict)?
                .as_str()
                .ok_or("verdict must serialize as string")?
                .to_owned();
            let score = ev.score_basis_points.map(i16::try_from).transpose()?;
            tx.execute(
                "INSERT INTO public.codenexus_v2_learning_judgments AS current
                     (submission_id, attempt, revoked, verdict, score_basis_points)
                 VALUES ($1, $2, false, $3, $4)
                 ON CONFLICT (submission_id) DO UPDATE SET
                     attempt = EXCLUDED.attempt,
                     revoked = EXCLUDED.revoked,
                     verdict = EXCLUDED.verdict,
                     score_basis_points = EXCLUDED.score_basis_points
                 WHERE (EXCLUDED.attempt, EXCLUDED.revoked) > (current.attempt, current.revoked)",
                &[&ev.submission_id, &ev.attempt, &verdict, &score],
            )?;
            return Ok(());
        }
        SubmissionJudgmentRevokedV1::EVENT_TYPE => {
            let ev: SubmissionJudgmentRevokedV1 = serde_json::from_value(entry.payload.clone())?;
            tx.execute(
                "INSERT INTO public.codenexus_v2_learning_judgments AS current
                     (submission_id, attempt, revoked, verdict, score_basis_points)
                 VALUES ($1, $2, true, NULL, NULL)
                 ON CONFLICT (submission_id) DO UPDATE SET
                     attempt = EXCLUDED.attempt,
                     revoked = EXCLUDED.revoked,
                     verdict = NULL,
                     score_basis_points = NULL
                 WHERE (EXCLUDED.attempt, EXCLUDED.revoked) > (current.attempt, current.revoked)",
                &[&ev.submission_id, &ev.attempt],
            )?;
            return Ok(());
        }
        RowChangedV1::EVENT_TYPE => {}
        _ => return Ok(()),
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
                    "DELETE FROM public.codenexus_v2_learning_proj_accounts WHERE id = $1::jsonb->>'id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_accounts (id, role, enabled)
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
                    "DELETE FROM public.codenexus_v2_learning_proj_ranking_names WHERE account_id = $1::jsonb->>'account_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_ranking_names (account_id, display_name)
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
                    "DELETE FROM public.codenexus_v2_learning_proj_site_operators WHERE teacher_id = $1::jsonb->>'teacher_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_site_operators (teacher_id)
                     VALUES ($1::jsonb->>'teacher_id') ON CONFLICT DO NOTHING",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_public_catalog" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_public_catalog WHERE problem_id = $1::jsonb->>'problem_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_public_catalog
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
                    "DELETE FROM public.codenexus_v2_learning_proj_problem_authors WHERE problem_id = $1::jsonb->>'problem_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_problem_authors (problem_id, teacher_id)
                     VALUES ($1::jsonb->>'problem_id', $1::jsonb->>'teacher_id')
                     ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_problem_statements" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_problem_statements
                     WHERE problem_id = $1::jsonb->>'problem_id' AND revision = $1::jsonb->>'revision'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_problem_statements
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
                    "DELETE FROM public.codenexus_v2_learning_proj_submissions WHERE id = $1::jsonb->>'id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_submissions
                         (id, learner_id, problem_id, revision, language, class_id, assignment_id, contest_id, received_at)
                     SELECT id, learner_id, problem_id, COALESCE(revision, ''), COALESCE(language, 'python3'),
                            class_id, assignment_id, contest_id, received_at
                     FROM jsonb_to_record($1) AS r(
                         id text, learner_id text, problem_id text, revision text, language text,
                         class_id text, assignment_id text, contest_id text, received_at bigint
                     )
                     ON CONFLICT (id) DO UPDATE SET
                         learner_id = EXCLUDED.learner_id, problem_id = EXCLUDED.problem_id,
                         revision = EXCLUDED.revision, language = EXCLUDED.language,
                         class_id = EXCLUDED.class_id, assignment_id = EXCLUDED.assignment_id,
                         contest_id = EXCLUDED.contest_id, received_at = EXCLUDED.received_at",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_tasks" | "codenexus_v2_cpp_tasks" => {
            if !is_delete {
                tx.execute(
                    "UPDATE public.codenexus_v2_learning_proj_submissions
                     SET attempt = COALESCE(($1::jsonb->>'attempt')::bigint, attempt),
                         result = NULLIF($1::jsonb->'result', 'null'::jsonb),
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
                    "DELETE FROM public.codenexus_v2_learning_proj_legacy_receipts
                     WHERE instance = $1::jsonb->>'instance' AND source_id = ($1::jsonb->>'source_id')::bigint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_legacy_receipts
                         (instance, source_id, owner, problem_id, submitted_at, language, status, source_score, confirmed_public_ac)
                     SELECT instance, source_id, owner, problem_id,
                            COALESCE(submitted_at, ''), COALESCE(language, ''), COALESCE(status, ''),
                            source_score, COALESCE(confirmed_public_ac, false)
                     FROM jsonb_to_record($1) AS r(
                         instance text, source_id bigint, owner text, problem_id text,
                         submitted_at text, language text, status text, source_score int,
                         confirmed_public_ac boolean
                     )
                     ON CONFLICT (instance, source_id) DO UPDATE SET
                         confirmed_public_ac = EXCLUDED.confirmed_public_ac,
                         status = EXCLUDED.status,
                         source_score = EXCLUDED.source_score",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_contest_ratings" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_contest_ratings WHERE account_id = $1::jsonb->>'account_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_contest_ratings
                         (account_id, rating, max_rating, contests_rated, last_delta, last_contest_id, updated_at)
                     SELECT account_id, rating, max_rating, contests_rated, last_delta, last_contest_id, updated_at
                     FROM jsonb_to_record($1) AS r(
                         account_id text, rating int, max_rating int, contests_rated int,
                         last_delta int, last_contest_id text, updated_at bigint
                     )
                     ON CONFLICT (account_id) DO UPDATE SET
                         rating = EXCLUDED.rating, max_rating = EXCLUDED.max_rating,
                         contests_rated = EXCLUDED.contests_rated, last_delta = EXCLUDED.last_delta,
                         last_contest_id = EXCLUDED.last_contest_id, updated_at = EXCLUDED.updated_at",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_contest_rating_history" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_contest_rating_history
                     WHERE contest_id = $1::jsonb->>'contest_id' AND account_id = $1::jsonb->>'account_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_contest_rating_history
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
        "codenexus_v2_school_rosters" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_school_rosters
                     WHERE school_id = $1::jsonb->>'school_id'
                       AND academic_year = ($1::jsonb->>'academic_year')::bigint
                       AND grade = ($1::jsonb->>'grade')::smallint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_school_rosters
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
        "codenexus_v2_assignments" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_assignments
                     WHERE class_id = $1::jsonb->>'class_id' AND assignment_id = $1::jsonb->>'assignment_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_assignments
                         (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
                     SELECT class_id, assignment_id, problem_id, revision, deadline, students, teachers
                     FROM jsonb_to_record($1) AS r(
                         class_id text, assignment_id text, problem_id text, revision text,
                         deadline bigint, students text[], teachers text[]
                     )
                     ON CONFLICT (class_id, assignment_id) DO UPDATE SET
                         problem_id = EXCLUDED.problem_id, revision = EXCLUDED.revision,
                         deadline = EXCLUDED.deadline, students = EXCLUDED.students,
                         teachers = EXCLUDED.teachers",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_assignment_extensions" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_assignment_extensions
                     WHERE class_id = $1::jsonb->>'class_id' AND assignment_id = $1::jsonb->>'assignment_id' AND learner_id = $1::jsonb->>'learner_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_assignment_extensions
                         (class_id, assignment_id, learner_id, extended_deadline)
                     SELECT class_id, assignment_id, learner_id, extended_deadline
                     FROM jsonb_to_record($1) AS r(
                         class_id text, assignment_id text, learner_id text, extended_deadline bigint
                     )
                     ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                         extended_deadline = EXCLUDED.extended_deadline",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_assignment_revisions" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_assignment_revisions
                     WHERE class_id = $1::jsonb->>'class_id' AND assignment_id = $1::jsonb->>'assignment_id' AND learner_id = $1::jsonb->>'learner_id'",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_assignment_revisions
                         (class_id, assignment_id, learner_id, status)
                     SELECT class_id, assignment_id, learner_id, status
                     FROM jsonb_to_record($1) AS r(
                         class_id text, assignment_id text, learner_id text, status text
                     )
                     ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET
                         status = EXCLUDED.status",
                    &[data],
                )?;
            }
        }
        "codenexus_v2_code_annotations" => {
            if is_delete {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_learning_proj_code_annotations WHERE id = ($1::jsonb->>'id')::bigint",
                    &[data],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_learning_proj_code_annotations
                         (id, class_id, assignment_id, submission_id)
                     SELECT id, class_id, assignment_id, submission_id
                     FROM jsonb_to_record($1) AS r(
                         id bigint, class_id text, assignment_id text, submission_id text
                     )
                     ON CONFLICT (id) DO NOTHING",
                    &[data],
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn learning_sync_step(
    client: &mut Client,
    bus: &mut StreamBus,
    consumer: &str,
    batch_size: u16,
    reclaim: bool,
) -> Result<u64> {
    let mut total = 0u64;
    let count = usize::from(batch_size);
    for stream in [streams::JUDGE, streams::CORE, streams::TEACHING] {
        total += poll_stream_once(
            client,
            bus,
            stream,
            consumer_groups::LEARNING,
            consumer,
            "codenexus_v2_learning_consumed_events",
            count,
            0,
            apply_learning_event,
        )?;
        if reclaim {
            total += reclaim_stream_once(
                client,
                bus,
                stream,
                consumer_groups::LEARNING,
                consumer,
                "codenexus_v2_learning_consumed_events",
                count,
                apply_learning_event,
            )?;
        }
    }
    Ok(total)
}
