CREATE TABLE IF NOT EXISTS public.codenexus_v2_notification_outbox (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    recipient_id text NOT NULL,
    kind text NOT NULL,
    title text NOT NULL,
    body text NOT NULL DEFAULT '',
    link_hash text NOT NULL DEFAULT '',
    created_at bigint NOT NULL DEFAULT floor(extract(epoch FROM clock_timestamp()))::bigint
);

CREATE INDEX IF NOT EXISTS codenexus_v2_notification_outbox_recipient_idx
    ON public.codenexus_v2_notification_outbox (recipient_id, id ASC);

-- Microsecond-precision timestamps for single-writer revision reconciliation:
-- Core inserts submissions (recording `created_at_ts`), while Teaching is the
-- sole writer to `codenexus_v2_assignment_revisions` (recording `opened_at_ts`).
ALTER TABLE IF EXISTS public.codenexus_v2_submissions
    ADD COLUMN IF NOT EXISTS created_at_ts timestamptz NOT NULL DEFAULT clock_timestamp();

ALTER TABLE IF EXISTS public.codenexus_v2_assignment_revisions
    ADD COLUMN IF NOT EXISTS opened_at_ts timestamptz NOT NULL DEFAULT clock_timestamp();

DO $$
DECLARE
    grant_role text;
    table_name text;
    sequence_name text;
    core_writable_tables text[] := ARRAY[
        'codenexus_v2_accounts',
        'codenexus_v2_ai_quota',
        'codenexus_v2_api_key_audit',
        'codenexus_v2_api_keys',
        'codenexus_v2_code_drafts',
        'codenexus_v2_code_templates',
        'codenexus_v2_compile_diagnostics',
        'codenexus_v2_contest_appeals',
        'codenexus_v2_contest_clarifications',
        'codenexus_v2_contest_eligible_students',
        'codenexus_v2_contest_hack_cases',
        'codenexus_v2_contest_hacks',
        'codenexus_v2_contest_problems',
        'codenexus_v2_contest_rating_history',
        'codenexus_v2_contest_rating_runs',
        'codenexus_v2_contest_ratings',
        'codenexus_v2_contest_registrations',
        'codenexus_v2_contest_team_members',
        'codenexus_v2_contest_teams',
        'codenexus_v2_contests',
        'codenexus_v2_correction_attempts',
        'codenexus_v2_correction_requests',
        'codenexus_v2_cpp_tasks',
        'codenexus_v2_judge_cases',
        'codenexus_v2_judge_corrections',
        'codenexus_v2_judge_details',
        'codenexus_v2_judge_faults',
        'codenexus_v2_judge_languages',
        'codenexus_v2_legacy_problem_grants',
        'codenexus_v2_legacy_receipts',
        'codenexus_v2_media_assets',
        'codenexus_v2_practice_ranking_names',
        'codenexus_v2_problem_authors',
        'codenexus_v2_problem_drafts',
        'codenexus_v2_problem_references',
        'codenexus_v2_problem_sequences',
        'codenexus_v2_problem_statements',
        'codenexus_v2_problem_versions',
        'codenexus_v2_public_catalog',
        'codenexus_v2_rejudges',
        'codenexus_v2_school_admins',
        'codenexus_v2_sessions',
        'codenexus_v2_site_operators',
        'codenexus_v2_site_settings',
        'codenexus_v2_submissions',
        'codenexus_v2_tasks',
        'codenexus_v2_virtual_sessions'
    ];
    core_read_only_relations text[] := ARRAY[
        'codenexus_v2_schema_migrations',
        'codenexus_v2_sample_results',
        'codenexus_v2_announcements',
        'codenexus_v2_content_reports',
        'codenexus_v2_grade_appeals',
        'codenexus_v2_assignments',
        'codenexus_v2_assignment_extensions',
        'codenexus_v2_assignment_revisions',
        'codenexus_v2_homework',
        'codenexus_v2_school_rosters',
        'codenexus_v2_class_tiers',
        'codenexus_v2_learning_judgments',
        'codenexus_v2_all_tasks',
        'codenexus_v2_visible_catalog',
        'codenexus_v2_scoped_statements',
        'codenexus_v2_active_contest_registrations',
        'codenexus_v2_learning_results',
        'codenexus_v2_practice_evidence'
    ];
BEGIN
    -- Strict single-writer Core gateway role (used when optional feature services run remote/off).
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_core') THEN
        EXECUTE 'REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM codenexus_core';
        EXECUTE 'REVOKE ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public FROM codenexus_core';
        EXECUTE 'ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public REVOKE ALL ON TABLES FROM codenexus_core';
        EXECUTE 'ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public REVOKE ALL ON SEQUENCES FROM codenexus_core';
        EXECUTE format('GRANT CONNECT ON DATABASE %I TO codenexus_core', current_database());
        EXECUTE 'GRANT USAGE ON SCHEMA public TO codenexus_core';

        FOREACH table_name IN ARRAY core_writable_tables LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_core', table_name);
                FOR sequence_name IN
                    SELECT sequence.relname
                    FROM pg_catalog.pg_class AS sequence
                    JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
                    WHERE sequence.relkind = 'S'
                      AND dependency.refobjid = to_regclass(format('public.%I', table_name))
                      AND dependency.deptype IN ('a', 'i')
                LOOP
                    EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_core', sequence_name);
                END LOOP;
            END IF;
        END LOOP;

        FOREACH table_name IN ARRAY core_read_only_relations LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_core', table_name);
            END IF;
        END LOOP;

        -- Outbox queues: Core is strictly an append-only producer (plus SELECT on outbox for /v2/ops/status).
        IF to_regclass('public.codenexus_v2_outbox') IS NOT NULL THEN
            EXECUTE 'GRANT SELECT, INSERT ON TABLE public.codenexus_v2_outbox TO codenexus_core';
        END IF;
        IF to_regclass('public.codenexus_v2_notification_outbox') IS NOT NULL THEN
            EXECUTE 'GRANT INSERT ON TABLE public.codenexus_v2_notification_outbox TO codenexus_core';
        END IF;
        FOREACH table_name IN ARRAY ARRAY['codenexus_v2_outbox', 'codenexus_v2_notification_outbox'] LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                FOR sequence_name IN
                    SELECT sequence.relname
                    FROM pg_catalog.pg_class AS sequence
                    JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
                    WHERE sequence.relkind = 'S'
                      AND dependency.refobjid = to_regclass(format('public.%I', table_name))
                      AND dependency.deptype IN ('a', 'i')
                LOOP
                    EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_core', sequence_name);
                END LOOP;
            END IF;
        END LOOP;
    END IF;

    -- Keep codenexus_web (single-process local dev mode) able to use notification_outbox.
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_web') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.codenexus_v2_notification_outbox TO codenexus_web';
        FOR sequence_name IN
            SELECT sequence.relname
            FROM pg_catalog.pg_class AS sequence
            JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
            WHERE sequence.relkind = 'S'
              AND dependency.refobjid = to_regclass('public.codenexus_v2_notification_outbox')
              AND dependency.deptype IN ('a', 'i')
        LOOP
            EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_web', sequence_name);
        END LOOP;
    END IF;

    -- Tighten worker: drop direct notifications access; append-only on both outboxes.
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_worker') THEN
        IF to_regclass('public.codenexus_v2_notifications') IS NOT NULL THEN
            EXECUTE 'REVOKE ALL PRIVILEGES ON TABLE public.codenexus_v2_notifications FROM codenexus_worker';
        END IF;
        IF to_regclass('public.codenexus_v2_outbox') IS NOT NULL THEN
            EXECUTE 'REVOKE UPDATE, DELETE ON TABLE public.codenexus_v2_outbox FROM codenexus_worker';
        END IF;
        EXECUTE 'GRANT INSERT ON TABLE public.codenexus_v2_notification_outbox TO codenexus_worker';
        FOR sequence_name IN
            SELECT sequence.relname
            FROM pg_catalog.pg_class AS sequence
            JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
            WHERE sequence.relkind = 'S'
              AND dependency.refobjid = to_regclass('public.codenexus_v2_notification_outbox')
              AND dependency.deptype IN ('a', 'i')
        LOOP
            EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_worker', sequence_name);
        END LOOP;
    END IF;

    -- Samples & Status: grant SELECT on contest eligibility/all_tasks relations queried by
    -- invoker-rights SQL helper functions (`codenexus_v2_visible_contest_problems`).
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_samples') THEN
        FOREACH table_name IN ARRAY ARRAY[
            'codenexus_v2_contest_eligible_students',
            'codenexus_v2_all_tasks'
        ] LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_samples', table_name);
            END IF;
        END LOOP;
    END IF;
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_status') THEN
        FOREACH table_name IN ARRAY ARRAY[
            'codenexus_v2_contest_eligible_students',
            'codenexus_v2_active_contest_registrations'
        ] LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_status', table_name);
            END IF;
        END LOOP;
    END IF;

    -- Community: sole writer to notifications & announcements; drains notification_outbox
    -- using `SELECT ... FOR UPDATE SKIP LOCKED` + `DELETE` (requires UPDATE + DELETE).
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_community') THEN
        IF to_regclass('public.codenexus_v2_api_keys') IS NOT NULL THEN
            EXECUTE 'GRANT SELECT ON TABLE public.codenexus_v2_api_keys TO codenexus_community';
        END IF;
        EXECUTE 'GRANT SELECT, UPDATE, DELETE ON TABLE public.codenexus_v2_notification_outbox TO codenexus_community';
    END IF;

    -- Learning: revoke leaked write grants on Core IDE drafts/templates, media assets, and authoring tables.
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_learning') THEN
        FOREACH table_name IN ARRAY ARRAY[
            'codenexus_v2_api_keys',
            'codenexus_v2_contest_eligible_students'
        ] LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_learning', table_name);
            END IF;
        END LOOP;
        FOREACH table_name IN ARRAY ARRAY[
            'codenexus_v2_code_templates',
            'codenexus_v2_code_drafts',
            'codenexus_v2_media_assets',
            'codenexus_v2_problem_drafts',
            'codenexus_v2_problem_references',
            'codenexus_v2_problem_sequences'
        ] LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                EXECUTE format('REVOKE INSERT, UPDATE, DELETE ON TABLE public.%I FROM codenexus_learning', table_name);
            END IF;
        END LOOP;
    END IF;

    -- Teaching: revoke leaked write grants on Core submissions/school_admins and Community notifications;
    -- grant read-only catalog views needed for problem binding & aggregate reporting,
    -- and append-only INSERT on notification_outbox.
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_teaching') THEN
        FOREACH table_name IN ARRAY ARRAY[
            'codenexus_v2_api_keys',
            'codenexus_v2_problem_statements',
            'codenexus_v2_problem_authors',
            'codenexus_v2_public_catalog',
            'codenexus_v2_legacy_problem_grants',
            'codenexus_v2_scoped_statements',
            'codenexus_v2_all_tasks'
        ] LOOP
            IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_teaching', table_name);
            END IF;
        END LOOP;
        IF to_regclass('public.codenexus_v2_submissions') IS NOT NULL THEN
            EXECUTE 'REVOKE INSERT, UPDATE, DELETE ON TABLE public.codenexus_v2_submissions FROM codenexus_teaching';
        END IF;
        IF to_regclass('public.codenexus_v2_school_admins') IS NOT NULL THEN
            EXECUTE 'REVOKE INSERT, UPDATE, DELETE ON TABLE public.codenexus_v2_school_admins FROM codenexus_teaching';
        END IF;
        IF to_regclass('public.codenexus_v2_notifications') IS NOT NULL THEN
            EXECUTE 'REVOKE ALL PRIVILEGES ON TABLE public.codenexus_v2_notifications FROM codenexus_teaching';
        END IF;
        EXECUTE 'GRANT INSERT ON TABLE public.codenexus_v2_notification_outbox TO codenexus_teaching';
        FOR sequence_name IN
            SELECT sequence.relname
            FROM pg_catalog.pg_class AS sequence
            JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
            WHERE sequence.relkind = 'S'
              AND dependency.refobjid = to_regclass('public.codenexus_v2_notification_outbox')
              AND dependency.deptype IN ('a', 'i')
        LOOP
            EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_teaching', sequence_name);
        END LOOP;
    END IF;

    -- Silence unused variable lint in older PL/pgSQL parsers.
    grant_role := 'ok';
END
$$;
