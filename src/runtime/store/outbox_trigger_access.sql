-- Only the owner installs these triggers. Writers need DML on the source table.
DO $$
DECLARE
    fn text;
BEGIN
    FOREACH fn IN ARRAY ARRAY[
        'codenexus_v2_core_capture_outbox',
        'codenexus_v2_community_capture_outbox',
        'codenexus_v2_teaching_capture_outbox',
        'codenexus_v2_teaching_notif_bridge'
    ] LOOP
        IF to_regprocedure(format('public.%I()', fn)) IS NOT NULL THEN
            EXECUTE format('ALTER FUNCTION public.%I() SET search_path = pg_catalog, pg_temp', fn);
            EXECUTE format('REVOKE EXECUTE ON FUNCTION public.%I() FROM PUBLIC', fn);
        END IF;
    END LOOP;
END $$;
