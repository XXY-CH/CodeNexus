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
