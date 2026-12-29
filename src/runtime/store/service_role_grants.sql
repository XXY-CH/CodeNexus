DO $$
DECLARE
    grant_role text;
    readable_tables text[];
    writable_tables text[];
    table_name text;
    sequence_name text;
BEGIN
    FOREACH grant_role IN ARRAY ARRAY[
        'codenexus_community', 'codenexus_learning',
        'codenexus_teaching', 'codenexus_events'
    ] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = grant_role) THEN
            EXECUTE format('REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM %I', grant_role);
            EXECUTE format('REVOKE ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public FROM %I', grant_role);
            EXECUTE format('ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public REVOKE ALL ON TABLES FROM %I', grant_role);
            EXECUTE format('ALTER DEFAULT PRIVILEGES FOR ROLE codenexus IN SCHEMA public REVOKE ALL ON SEQUENCES FROM %I', grant_role);
        END IF;
    END LOOP;

    FOR grant_role, readable_tables, writable_tables IN
        SELECT * FROM (VALUES
            (
                'codenexus_community',
                ARRAY[
                    'codenexus_v2_accounts', 'codenexus_v2_sessions',
                    'codenexus_v2_all_tasks', 'codenexus_v2_contest_rating_history',
                    'codenexus_v2_contests', 'codenexus_v2_contest_ratings',
                    'codenexus_v2_judge_details',
                    'codenexus_v2_practice_evidence', 'codenexus_v2_practice_ranking_names',
                    'codenexus_v2_problem_discussions', 'codenexus_v2_submissions',
                    'codenexus_v2_tasks', 'codenexus_v2_visible_catalog',
                    'codenexus_v2_announcements', 'codenexus_v2_content_reports',
                    'codenexus_v2_direct_messages', 'codenexus_v2_notifications',
                    'codenexus_v2_school_admins', 'codenexus_v2_school_rosters',
                    'codenexus_v2_site_operators', 'codenexus_v2_study_group_lists',
                    'codenexus_v2_study_group_members', 'codenexus_v2_study_groups',
                    'codenexus_v2_user_follows'
                ],
                ARRAY[
                    'codenexus_v2_problem_discussions', 'codenexus_v2_announcements',
                    'codenexus_v2_content_reports', 'codenexus_v2_direct_messages',
                    'codenexus_v2_notifications', 'codenexus_v2_study_groups',
                    'codenexus_v2_study_group_lists', 'codenexus_v2_study_group_members',
                    'codenexus_v2_user_follows'
                ]
            ),
            (
                'codenexus_learning',
                ARRAY[
                    'codenexus_v2_accounts', 'codenexus_v2_sessions',
                    'codenexus_v2_assignments',
                    'codenexus_v2_active_contest_registrations', 'codenexus_v2_all_tasks',
                    'codenexus_v2_assignment_extensions', 'codenexus_v2_assignment_revisions',
                    'codenexus_v2_code_annotations', 'codenexus_v2_compile_diagnostics',
                    'codenexus_v2_contest_problems', 'codenexus_v2_contest_rating_history',
                    'codenexus_v2_contest_ratings', 'codenexus_v2_contests',
                    'codenexus_v2_judge_details', 'codenexus_v2_learning_results',
                    'codenexus_v2_code_templates',
                    'codenexus_v2_legacy_receipts', 'codenexus_v2_personal_lists',
                    'codenexus_v2_saved_problems', 'codenexus_v2_media_assets',
                    'codenexus_v2_track_stages', 'codenexus_v2_training_tracks',
                    'codenexus_v2_practice_ranking_names', 'codenexus_v2_problem_authors',
                    'codenexus_v2_problem_drafts', 'codenexus_v2_problem_references',
                    'codenexus_v2_problem_statements', 'codenexus_v2_problem_versions',
                    'codenexus_v2_scoped_statements', 'codenexus_v2_submissions',
                    'codenexus_v2_visible_catalog', 'codenexus_v2_wrong_book',
                    'codenexus_v2_tasks', 'codenexus_v2_cpp_tasks',
                    'codenexus_v2_site_operators', 'codenexus_v2_school_rosters',
                    'codenexus_v2_problem_sequences', 'codenexus_v2_code_drafts'
                ],
                ARRAY[
                    'codenexus_v2_code_templates', 'codenexus_v2_code_drafts',
                    'codenexus_v2_wrong_book', 'codenexus_v2_personal_lists',
                    'codenexus_v2_saved_problems', 'codenexus_v2_training_tracks',
                    'codenexus_v2_track_stages', 'codenexus_v2_media_assets',
                    'codenexus_v2_problem_drafts', 'codenexus_v2_problem_references',
                    'codenexus_v2_problem_sequences'
                ]
            ),
            (
                'codenexus_teaching',
                ARRAY[
                    'codenexus_v2_accounts', 'codenexus_v2_sessions',
                    'codenexus_v2_assignments', 'codenexus_v2_assignment_extensions',
                    'codenexus_v2_assignment_revisions', 'codenexus_v2_code_annotations',
                    'codenexus_v2_grade_appeals', 'codenexus_v2_homework',
                    'codenexus_v2_school_admins', 'codenexus_v2_school_rosters',
                    'codenexus_v2_submissions', 'codenexus_v2_class_tiers',
                    'codenexus_v2_contests', 'codenexus_v2_contest_problems',
                    'codenexus_v2_contest_registrations', 'codenexus_v2_problem_versions',
                    'codenexus_v2_judge_details', 'codenexus_v2_tasks',
                    'codenexus_v2_cpp_tasks', 'codenexus_v2_site_operators',
                    'codenexus_v2_notifications'
                ],
                ARRAY[
                    'codenexus_v2_assignments', 'codenexus_v2_assignment_extensions',
                    'codenexus_v2_assignment_revisions', 'codenexus_v2_code_annotations',
                    'codenexus_v2_grade_appeals', 'codenexus_v2_homework',
                    'codenexus_v2_school_admins', 'codenexus_v2_school_rosters',
                    'codenexus_v2_submissions', 'codenexus_v2_class_tiers',
                    'codenexus_v2_notifications'
                ]
            ),
            (
                'codenexus_events',
                ARRAY[
                    'codenexus_v2_outbox', 'codenexus_v2_submissions',
                    'codenexus_v2_all_tasks', 'codenexus_v2_learning_judgments'
                ],
                ARRAY[
                    'codenexus_v2_outbox', 'codenexus_v2_learning_judgments'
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
END
$$;
