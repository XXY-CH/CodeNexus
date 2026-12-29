DO $$
DECLARE
    grant_role text;
    readable_tables text[];
    writable_tables text[];
    table_name text;
    sequence_name text;
    obj record;
BEGIN
    FOREACH grant_role IN ARRAY ARRAY[
        'codenexus_web', 'codenexus_worker',
        'codenexus_status', 'codenexus_samples'
    ] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = grant_role) THEN
            EXECUTE format('REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM %I', grant_role);
            EXECUTE format('REVOKE ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public FROM %I', grant_role);
            EXECUTE format('ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public REVOKE ALL ON TABLES FROM %I', grant_role);
            EXECUTE format('ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public REVOKE ALL ON SEQUENCES FROM %I', grant_role);
        END IF;
    END LOOP;

    -- codenexus_web: non-superuser runtime role for the HTTP gateway (including local fallback
    -- routes when optional feature services run in-process). Zero DDL, read-only schema_migrations.
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_web') THEN
        EXECUTE format('GRANT CONNECT ON DATABASE %I TO codenexus_web', current_database());
        EXECUTE 'GRANT USAGE ON SCHEMA public TO codenexus_web';
        FOR obj IN
            SELECT c.relname, c.relkind
            FROM pg_catalog.pg_class AS c
            JOIN pg_catalog.pg_namespace AS n ON n.oid = c.relnamespace
            WHERE n.nspname = 'public'
              AND c.relname LIKE 'codenexus_v2_%'
              AND c.relkind IN ('r', 'p', 'v', 'S')
        LOOP
            IF obj.relkind IN ('r', 'p') THEN
                IF obj.relname = 'codenexus_v2_schema_migrations' THEN
                    EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_web', obj.relname);
                ELSE
                    EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_web', obj.relname);
                END IF;
            ELSIF obj.relkind = 'v' THEN
                EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_web', obj.relname);
            ELSIF obj.relkind = 'S' THEN
                EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO codenexus_web', obj.relname);
            END IF;
        END LOOP;
    END IF;

    -- Scoped least-privilege roles for worker, status, and samples.
    FOR grant_role, readable_tables, writable_tables IN
        SELECT * FROM (VALUES
            (
                'codenexus_worker',
                ARRAY[
                    'codenexus_v2_schema_migrations',
                    'codenexus_v2_judge_languages',
                    'codenexus_v2_problem_versions',
                    'codenexus_v2_problem_references',
                    'codenexus_v2_judge_cases',
                    'codenexus_v2_submissions',
                    'codenexus_v2_tasks',
                    'codenexus_v2_cpp_tasks',
                    'codenexus_v2_all_tasks',
                    'codenexus_v2_judge_details',
                    'codenexus_v2_compile_diagnostics',
                    'codenexus_v2_judge_faults',
                    'codenexus_v2_outbox',
                    'codenexus_v2_contest_hacks',
                    'codenexus_v2_contest_hack_cases',
                    'codenexus_v2_contest_problems',
                    'codenexus_v2_contests',
                    'codenexus_v2_notifications'
                ],
                ARRAY[
                    'codenexus_v2_tasks',
                    'codenexus_v2_cpp_tasks',
                    'codenexus_v2_judge_details',
                    'codenexus_v2_compile_diagnostics',
                    'codenexus_v2_judge_faults',
                    'codenexus_v2_outbox',
                    'codenexus_v2_contest_hacks',
                    'codenexus_v2_contest_hack_cases',
                    'codenexus_v2_notifications'
                ]
            ),
            (
                'codenexus_status',
                ARRAY[
                    'codenexus_v2_accounts',
                    'codenexus_v2_sessions',
                    'codenexus_v2_api_keys',
                    'codenexus_v2_submissions',
                    'codenexus_v2_tasks',
                    'codenexus_v2_cpp_tasks',
                    'codenexus_v2_all_tasks',
                    'codenexus_v2_judge_corrections',
                    'codenexus_v2_judge_languages',
                    'codenexus_v2_judge_details',
                    'codenexus_v2_problem_versions',
                    'codenexus_v2_public_catalog',
                    'codenexus_v2_visible_catalog',
                    'codenexus_v2_problem_statements',
                    'codenexus_v2_contests',
                    'codenexus_v2_contest_registrations',
                    'codenexus_v2_contest_ratings',
                    'codenexus_v2_contest_rating_history',
                    'codenexus_v2_assignments',
                    'codenexus_v2_practice_evidence',
                    'codenexus_v2_practice_ranking_names',
                    'codenexus_v2_school_rosters',
                    'codenexus_v2_school_admins',
                    'codenexus_v2_site_operators'
                ],
                ARRAY[
                    'codenexus_v2_accounts',
                    'codenexus_v2_sessions',
                    'codenexus_v2_api_keys',
                    'codenexus_v2_submissions',
                    'codenexus_v2_tasks',
                    'codenexus_v2_cpp_tasks'
                ]
            ),
            (
                'codenexus_samples',
                ARRAY[
                    'codenexus_v2_accounts',
                    'codenexus_v2_sessions',
                    'codenexus_v2_api_keys',
                    'codenexus_v2_site_operators',
                    'codenexus_v2_school_admins',
                    'codenexus_v2_school_rosters',
                    'codenexus_v2_judge_languages',
                    'codenexus_v2_problem_versions',
                    'codenexus_v2_public_catalog',
                    'codenexus_v2_scoped_statements',
                    'codenexus_v2_visible_catalog',
                    'codenexus_v2_problem_statements',
                    'codenexus_v2_assignments',
                    'codenexus_v2_contests',
                    'codenexus_v2_contest_problems',
                    'codenexus_v2_contest_registrations',
                    'codenexus_v2_active_contest_registrations',
                    'codenexus_v2_contest_teams',
                    'codenexus_v2_contest_team_members',
                    'codenexus_v2_virtual_sessions',
                    'codenexus_v2_problem_authors',
                    'codenexus_v2_problem_drafts',
                    'codenexus_v2_sample_results',
                    'codenexus_v2_submissions',
                    'codenexus_v2_tasks',
                    'codenexus_v2_cpp_tasks',
                    'codenexus_v2_compile_diagnostics',
                    'codenexus_v2_legacy_problem_grants'
                ],
                ARRAY[
                    'codenexus_v2_sample_results'
                ]
            )
        ) AS grants(role_name, read_tables, write_tables)
    LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = grant_role) THEN
            EXECUTE format('GRANT CONNECT ON DATABASE %I TO %I', current_database(), grant_role);
            EXECUTE format('GRANT USAGE ON SCHEMA public TO %I', grant_role);

            FOREACH table_name IN ARRAY readable_tables LOOP
                IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                    EXECUTE format('GRANT SELECT ON TABLE public.%I TO %I', table_name, grant_role);
                END IF;
            END LOOP;

            FOREACH table_name IN ARRAY writable_tables LOOP
                IF to_regclass(format('public.%I', table_name)) IS NOT NULL THEN
                    EXECUTE format('GRANT INSERT, UPDATE, DELETE ON TABLE public.%I TO %I', table_name, grant_role);
                    FOR sequence_name IN
                        SELECT sequence.relname
                        FROM pg_catalog.pg_class AS sequence
                        JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
                        WHERE sequence.relkind = 'S'
                          AND dependency.refobjid = to_regclass(format('public.%I', table_name))
                          AND dependency.deptype IN ('a', 'i')
                    LOOP
                        EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO %I', sequence_name, grant_role);
                    END LOOP;
                END IF;
            END LOOP;
        END IF;
    END LOOP;

    -- Trigger codenexus_v2_result_standings_changed() runs as INVOKER on task
    -- completion/insertion and increments contests.standings_revision. Grant
    -- column-level UPDATE so worker and status cannot modify any other contest column.
    IF to_regclass('public.codenexus_v2_contests') IS NOT NULL THEN
        FOREACH grant_role IN ARRAY ARRAY['codenexus_worker', 'codenexus_status'] LOOP
            IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = grant_role) THEN
                EXECUTE format(
                    'GRANT UPDATE (standings_revision) ON TABLE public.codenexus_v2_contests TO %I',
                    grant_role
                );
            END IF;
        END LOOP;
    END IF;
END
$$;
