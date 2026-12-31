-- Least-privilege grants for Core projections, domain outbox, and Events relay/consumer.
DO $$
DECLARE
    tbl text;
    r text;
    seq text;
    core_proj_tables text[] := ARRAY[
        'codenexus_v2_core_proj_announcements',
        'codenexus_v2_core_proj_content_reports',
        'codenexus_v2_core_proj_school_rosters',
        'codenexus_v2_core_proj_homework',
        'codenexus_v2_core_proj_assignments',
        'codenexus_v2_core_proj_assignment_extensions',
        'codenexus_v2_core_proj_assignment_revisions',
        'codenexus_v2_core_proj_grade_appeals',
        'codenexus_v2_core_proj_class_tiers'
    ];
BEGIN
    -- Revoke any broad pre-existing grants on newly introduced Core isolation tables.
    FOREACH r IN ARRAY ARRAY[
        'codenexus_core', 'codenexus_web', 'codenexus_worker', 'codenexus_status',
        'codenexus_samples', 'codenexus_community', 'codenexus_learning',
        'codenexus_teaching', 'codenexus_events'
    ] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = r) THEN
            FOREACH tbl IN ARRAY core_proj_tables || ARRAY['codenexus_v2_domain_outbox', 'codenexus_v2_core_consumed_events'] LOOP
                IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
                    EXECUTE format('REVOKE ALL PRIVILEGES ON TABLE public.%I FROM %I', tbl, r);
                END IF;
            END LOOP;
        END IF;
    END LOOP;

    -- Core runtime readers: SELECT only on Core local projection tables.
    FOREACH r IN ARRAY ARRAY['codenexus_core', 'codenexus_web', 'codenexus_worker', 'codenexus_status', 'codenexus_samples'] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = r) THEN
            FOREACH tbl IN ARRAY core_proj_tables LOOP
                IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
                    EXECUTE format('GRANT SELECT ON TABLE public.%I TO %I', tbl, r);
                END IF;
            END LOOP;
        END IF;
    END LOOP;

    -- Core/Worker/Status: INSERT-only on codenexus_v2_domain_outbox.
    FOREACH r IN ARRAY ARRAY['codenexus_core', 'codenexus_web', 'codenexus_worker', 'codenexus_status'] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = r) THEN
            EXECUTE format('GRANT INSERT ON TABLE public.codenexus_v2_domain_outbox TO %I', r);
            FOR seq IN
                SELECT sequence.relname
                FROM pg_catalog.pg_class AS sequence
                JOIN pg_catalog.pg_depend AS dependency ON dependency.objid = sequence.oid
                WHERE sequence.relkind = 'S'
                  AND dependency.refobjid = to_regclass('public.codenexus_v2_domain_outbox')
                  AND dependency.deptype IN ('a', 'i')
            LOOP
                EXECUTE format('GRANT USAGE, SELECT ON SEQUENCE public.%I TO %I', seq, r);
            END LOOP;
        END IF;
    END LOOP;

    -- Events daemon: sole writer on Core projection tables + core_consumed_events,
    -- and consumer/relay on outbox, domain_outbox, and notification_outbox.
    IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_events') THEN
        EXECUTE format('GRANT CONNECT ON DATABASE %I TO codenexus_events', current_database());
        EXECUTE 'GRANT USAGE ON SCHEMA public TO codenexus_events';
        EXECUTE 'GRANT SELECT, UPDATE, DELETE ON TABLE public.codenexus_v2_domain_outbox TO codenexus_events';
        EXECUTE 'GRANT SELECT, UPDATE, DELETE ON TABLE public.codenexus_v2_notification_outbox TO codenexus_events';
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.codenexus_v2_core_consumed_events TO codenexus_events';
        FOREACH tbl IN ARRAY ARRAY[
            'codenexus_v2_core_proj_announcements',
            'codenexus_v2_core_proj_content_reports',
            'codenexus_v2_core_proj_school_rosters',
            'codenexus_v2_core_proj_homework',
            'codenexus_v2_core_proj_assignments',
            'codenexus_v2_core_proj_assignment_extensions',
            'codenexus_v2_core_proj_assignment_revisions',
            'codenexus_v2_core_proj_grade_appeals',
            'codenexus_v2_core_proj_class_tiers'
        ] LOOP
            IF to_regclass(format('public.%I', tbl)) IS NOT NULL THEN
                EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_events', tbl);
            END IF;
        END LOOP;
    END IF;
END $$;
