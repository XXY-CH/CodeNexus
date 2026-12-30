-- Single-DB mode projection backfill & least-privilege grants for co-located domain tables.
-- Executed ONLY in single-DB dev/fixture mode (never in `--core-only` 4-DB cluster mode).

INSERT INTO public.codenexus_v2_community_proj_accounts (id, role, enabled)
SELECT id, role, enabled FROM public.codenexus_v2_accounts
ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled;

INSERT INTO public.codenexus_v2_learning_proj_accounts (id, role, enabled)
SELECT id, role, enabled FROM public.codenexus_v2_accounts
ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled;

INSERT INTO public.codenexus_v2_teaching_proj_accounts (id, role, enabled)
SELECT id, role, enabled FROM public.codenexus_v2_accounts
ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, enabled = EXCLUDED.enabled;

INSERT INTO public.codenexus_v2_community_proj_ranking_names (account_id, display_name)
SELECT account_id, display_name FROM public.codenexus_v2_practice_ranking_names
ON CONFLICT (account_id) DO UPDATE SET display_name = EXCLUDED.display_name;

INSERT INTO public.codenexus_v2_learning_proj_ranking_names (account_id, display_name)
SELECT account_id, display_name FROM public.codenexus_v2_practice_ranking_names
ON CONFLICT (account_id) DO UPDATE SET display_name = EXCLUDED.display_name;

INSERT INTO public.codenexus_v2_community_proj_site_operators (teacher_id)
SELECT teacher_id FROM public.codenexus_v2_site_operators ON CONFLICT DO NOTHING;

INSERT INTO public.codenexus_v2_learning_proj_site_operators (teacher_id)
SELECT teacher_id FROM public.codenexus_v2_site_operators ON CONFLICT DO NOTHING;

INSERT INTO public.codenexus_v2_community_proj_school_admins (school_id, teacher_id)
SELECT school_id, teacher_id FROM public.codenexus_v2_school_admins ON CONFLICT DO NOTHING;

INSERT INTO public.codenexus_v2_teaching_proj_school_admins (school_id, teacher_id)
SELECT school_id, teacher_id FROM public.codenexus_v2_school_admins ON CONFLICT DO NOTHING;

INSERT INTO public.codenexus_v2_teaching_proj_problem_versions (problem_id, revision)
SELECT problem_id, revision FROM public.codenexus_v2_problem_versions ON CONFLICT DO NOTHING;

INSERT INTO public.codenexus_v2_community_proj_problem_authors (problem_id, teacher_id)
SELECT problem_id, teacher_id FROM public.codenexus_v2_problem_authors
ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id;

INSERT INTO public.codenexus_v2_learning_proj_problem_authors (problem_id, teacher_id)
SELECT problem_id, teacher_id FROM public.codenexus_v2_problem_authors
ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id;

INSERT INTO public.codenexus_v2_teaching_proj_problem_authors (problem_id, teacher_id)
SELECT problem_id, teacher_id FROM public.codenexus_v2_problem_authors
ON CONFLICT (problem_id) DO UPDATE SET teacher_id = EXCLUDED.teacher_id;

INSERT INTO public.codenexus_v2_community_proj_problem_statements
    (problem_id, revision, title, difficulty, tags, public_at, publication_order)
SELECT problem_id, revision, title, difficulty, tags, public_at, publication_order
FROM public.codenexus_v2_problem_statements
ON CONFLICT (problem_id, revision) DO UPDATE SET
    title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags,
    public_at = EXCLUDED.public_at, publication_order = EXCLUDED.publication_order;

INSERT INTO public.codenexus_v2_learning_proj_problem_statements
    (problem_id, revision, title, difficulty, tags, public_at, publication_order)
SELECT problem_id, revision, title, difficulty, tags, public_at, publication_order
FROM public.codenexus_v2_problem_statements
ON CONFLICT (problem_id, revision) DO UPDATE SET
    title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags,
    public_at = EXCLUDED.public_at, publication_order = EXCLUDED.publication_order;

INSERT INTO public.codenexus_v2_teaching_proj_problem_statements
    (problem_id, revision, public_at, publication_order)
SELECT problem_id, revision, public_at, publication_order
FROM public.codenexus_v2_problem_statements
ON CONFLICT (problem_id, revision) DO UPDATE SET
    public_at = EXCLUDED.public_at, publication_order = EXCLUDED.publication_order;

INSERT INTO public.codenexus_v2_community_proj_public_catalog (problem_id, revision, title, difficulty, tags)
SELECT problem_id, revision, title, difficulty, tags FROM public.codenexus_v2_public_catalog
ON CONFLICT (problem_id) DO UPDATE SET
    revision = EXCLUDED.revision, title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags;

INSERT INTO public.codenexus_v2_learning_proj_public_catalog (problem_id, revision, title, difficulty, tags)
SELECT problem_id, revision, title, difficulty, tags FROM public.codenexus_v2_public_catalog
ON CONFLICT (problem_id) DO UPDATE SET
    revision = EXCLUDED.revision, title = EXCLUDED.title, difficulty = EXCLUDED.difficulty, tags = EXCLUDED.tags;

INSERT INTO public.codenexus_v2_teaching_proj_public_catalog (problem_id, revision)
SELECT problem_id, revision FROM public.codenexus_v2_public_catalog
ON CONFLICT (problem_id) DO UPDATE SET revision = EXCLUDED.revision;

INSERT INTO public.codenexus_v2_teaching_proj_legacy_problem_grants (problem_id, revision, teacher_id)
SELECT problem_id, revision, teacher_id FROM public.codenexus_v2_legacy_problem_grants ON CONFLICT DO NOTHING;

INSERT INTO public.codenexus_v2_community_proj_submissions
    (id, learner_id, problem_id, language, class_id, contest_id, received_at, result, score_basis_points)
SELECT s.id, s.learner_id, s.problem_id, s.language, s.class_id, s.contest_id, s.received_at,
       t.result, t.score_basis_points
FROM public.codenexus_v2_submissions s
LEFT JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
ON CONFLICT (id) DO UPDATE SET result = EXCLUDED.result, score_basis_points = EXCLUDED.score_basis_points;

INSERT INTO public.codenexus_v2_learning_proj_submissions
    (id, learner_id, problem_id, revision, language, class_id, assignment_id, contest_id, received_at, attempt, result, score_basis_points)
SELECT s.id, s.learner_id, s.problem_id, s.revision, s.language, s.class_id, s.assignment_id, s.contest_id, s.received_at,
       COALESCE(t.attempt, 0), t.result, t.score_basis_points
FROM public.codenexus_v2_submissions s
LEFT JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
ON CONFLICT (id) DO UPDATE SET attempt = EXCLUDED.attempt, result = EXCLUDED.result, score_basis_points = EXCLUDED.score_basis_points;

INSERT INTO public.codenexus_v2_teaching_proj_submissions
    (id, learner_id, problem_id, revision, language, class_id, assignment_id, received_at, created_at_ts, result, partial_score)
SELECT s.id, s.learner_id, s.problem_id, s.revision, s.language, s.class_id, s.assignment_id, s.received_at, s.created_at_ts,
       COALESCE(pt.result, ct.result), COALESCE(pt.partial_score, ct.partial_score)
FROM public.codenexus_v2_submissions s
LEFT JOIN public.codenexus_v2_tasks pt ON s.language = 'python3' AND pt.submission_id = s.id
LEFT JOIN public.codenexus_v2_cpp_tasks ct ON s.language <> 'python3' AND ct.submission_id = s.id
ON CONFLICT (id) DO UPDATE SET result = EXCLUDED.result, partial_score = EXCLUDED.partial_score;

INSERT INTO public.codenexus_v2_community_proj_legacy_receipts (instance, source_id, owner, problem_id, confirmed_public_ac)
SELECT instance, source_id, owner, problem_id, confirmed_public_ac FROM public.codenexus_v2_legacy_receipts
ON CONFLICT (instance, source_id) DO UPDATE SET confirmed_public_ac = EXCLUDED.confirmed_public_ac;

INSERT INTO public.codenexus_v2_learning_proj_legacy_receipts
    (instance, source_id, owner, problem_id, submitted_at, language, status, source_score, confirmed_public_ac)
SELECT instance, source_id, owner, problem_id, submitted_at, language, status, source_score, confirmed_public_ac
FROM public.codenexus_v2_legacy_receipts
ON CONFLICT (instance, source_id) DO UPDATE SET confirmed_public_ac = EXCLUDED.confirmed_public_ac;

INSERT INTO public.codenexus_v2_community_proj_contests (contest_id, title)
SELECT contest_id, title FROM public.codenexus_v2_contests
ON CONFLICT (contest_id) DO UPDATE SET title = EXCLUDED.title;

INSERT INTO public.codenexus_v2_learning_proj_contest_ratings
    (account_id, rating, max_rating, contests_rated, last_delta, last_contest_id, updated_at)
SELECT account_id, rating, max_rating, contests_rated, last_delta, last_contest_id, updated_at
FROM public.codenexus_v2_contest_ratings
ON CONFLICT (account_id) DO UPDATE SET rating = EXCLUDED.rating, max_rating = EXCLUDED.max_rating, contests_rated = EXCLUDED.contests_rated;

INSERT INTO public.codenexus_v2_community_proj_contest_rating_history
    (contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at)
SELECT contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at
FROM public.codenexus_v2_contest_rating_history
ON CONFLICT (contest_id, account_id) DO UPDATE SET rating_after = EXCLUDED.rating_after, delta = EXCLUDED.delta;

INSERT INTO public.codenexus_v2_learning_proj_contest_rating_history
    (contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at)
SELECT contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at
FROM public.codenexus_v2_contest_rating_history
ON CONFLICT (contest_id, account_id) DO UPDATE SET rating_after = EXCLUDED.rating_after, delta = EXCLUDED.delta;

INSERT INTO public.codenexus_v2_community_proj_school_rosters (school_id, academic_year, grade, publication, classes)
SELECT school_id, academic_year, grade, publication, classes FROM public.codenexus_v2_school_rosters
ON CONFLICT (school_id, academic_year, grade) DO UPDATE SET publication = EXCLUDED.publication, classes = EXCLUDED.classes;

INSERT INTO public.codenexus_v2_learning_proj_school_rosters (school_id, academic_year, grade, publication, classes)
SELECT school_id, academic_year, grade, publication, classes FROM public.codenexus_v2_school_rosters
ON CONFLICT (school_id, academic_year, grade) DO UPDATE SET publication = EXCLUDED.publication, classes = EXCLUDED.classes;

INSERT INTO public.codenexus_v2_learning_proj_assignments (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
SELECT class_id, assignment_id, problem_id, revision, deadline, students, teachers FROM public.codenexus_v2_assignments
ON CONFLICT (class_id, assignment_id) DO UPDATE SET deadline = EXCLUDED.deadline, students = EXCLUDED.students, teachers = EXCLUDED.teachers;

INSERT INTO public.codenexus_v2_learning_proj_assignment_extensions (class_id, assignment_id, learner_id, extended_deadline)
SELECT class_id, assignment_id, learner_id, extended_deadline FROM public.codenexus_v2_assignment_extensions
ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET extended_deadline = EXCLUDED.extended_deadline;

INSERT INTO public.codenexus_v2_learning_proj_assignment_revisions (class_id, assignment_id, learner_id, status)
SELECT class_id, assignment_id, learner_id, status FROM public.codenexus_v2_assignment_revisions
ON CONFLICT (class_id, assignment_id, learner_id) DO UPDATE SET status = EXCLUDED.status;

INSERT INTO public.codenexus_v2_learning_proj_code_annotations (id, class_id, assignment_id, submission_id)
SELECT id, class_id, assignment_id, submission_id FROM public.codenexus_v2_code_annotations
ON CONFLICT (id) DO NOTHING;

-- Single-DB role grants for newly added projection, outbox, and consumed_events tables.
DO $$
DECLARE
    obj RECORD;
    r TEXT;
BEGIN
    FOREACH r IN ARRAY ARRAY[
        'codenexus_core', 'codenexus_web', 'codenexus_worker', 'codenexus_status',
        'codenexus_samples', 'codenexus_community', 'codenexus_learning',
        'codenexus_teaching', 'codenexus_events'
    ] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = r) THEN
            FOR obj IN
                SELECT c.relname FROM pg_catalog.pg_class c
                JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p', 'v')
                  AND (
                      c.relname IN (
                          'codenexus_v2_community_outbox', 'codenexus_v2_community_consumed_events',
                          'codenexus_v2_learning_consumed_events',
                          'codenexus_v2_teaching_outbox', 'codenexus_v2_teaching_notification_outbox',
                          'codenexus_v2_teaching_consumed_events'
                      )
                      OR c.relname LIKE 'codenexus_v2_community_proj_%'
                      OR c.relname LIKE 'codenexus_v2_learning_proj_%'
                      OR c.relname LIKE 'codenexus_v2_teaching_proj_%'
                  )
            LOOP
                EXECUTE format('REVOKE ALL PRIVILEGES ON TABLE public.%I FROM %I', obj.relname, r);
            END LOOP;
        END IF;
    END LOOP;

    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_community') THEN
        FOR obj IN
            SELECT c.relname, c.relkind FROM pg_catalog.pg_class c
            JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
            WHERE n.nspname = 'public'
              AND (c.relname IN ('codenexus_v2_community_outbox', 'codenexus_v2_community_consumed_events')
                   OR c.relname LIKE 'codenexus_v2_community_proj_%')
        LOOP
            IF obj.relkind IN ('r', 'p') THEN
                EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_community', obj.relname);
            ELSIF obj.relkind = 'v' THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_community', obj.relname);
            END IF;
        END LOOP;
    END IF;
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_learning') THEN
        FOR obj IN
            SELECT c.relname, c.relkind FROM pg_catalog.pg_class c
            JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
            WHERE n.nspname = 'public'
              AND (c.relname = 'codenexus_v2_learning_consumed_events'
                   OR c.relname LIKE 'codenexus_v2_learning_proj_%')
        LOOP
            IF obj.relkind IN ('r', 'p') THEN
                EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_learning', obj.relname);
            ELSIF obj.relkind = 'v' THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_learning', obj.relname);
            END IF;
        END LOOP;
    END IF;
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_teaching') THEN
        FOR obj IN
            SELECT c.relname, c.relkind FROM pg_catalog.pg_class c
            JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
            WHERE n.nspname = 'public'
              AND (c.relname IN ('codenexus_v2_teaching_outbox', 'codenexus_v2_teaching_notification_outbox', 'codenexus_v2_teaching_consumed_events')
                   OR c.relname LIKE 'codenexus_v2_teaching_proj_%')
        LOOP
            IF obj.relkind IN ('r', 'p') THEN
                EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_teaching', obj.relname);
            ELSIF obj.relkind = 'v' THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_teaching', obj.relname);
            END IF;
        END LOOP;
    END IF;
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_web') THEN
        FOR obj IN
            SELECT c.relname, c.relkind FROM pg_catalog.pg_class c
            JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
            WHERE n.nspname = 'public'
              AND (c.relname LIKE 'codenexus_v2_%_proj_%'
                   OR c.relname LIKE 'codenexus_v2_%_outbox'
                   OR c.relname LIKE 'codenexus_v2_%_consumed_events')
        LOOP
            IF obj.relkind IN ('r', 'p') THEN
                EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_web', obj.relname);
            ELSIF obj.relkind = 'v' THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_web', obj.relname);
            END IF;
        END LOOP;
    END IF;
    -- Sequence usage for identity columns on the new outboxes
    FOR obj IN
        SELECT c.relname FROM pg_catalog.pg_class c
        JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'public' AND c.relkind = 'S'
          AND (c.relname LIKE 'codenexus_v2_%outbox%')
    LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_web') THEN
            EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_web', obj.relname);
        END IF;
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_community') AND obj.relname LIKE 'codenexus_v2_community_%' THEN
            EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_community', obj.relname);
        END IF;
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_teaching') AND obj.relname LIKE 'codenexus_v2_teaching_%' THEN
            EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_teaching', obj.relname);
        END IF;
    END LOOP;
END $$;
