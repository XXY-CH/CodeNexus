-- Session checks need identity and account state. Login and password changes
-- are handled by Status and the gateway.
DO $$
DECLARE
    service text;
BEGIN
    FOREACH service IN ARRAY ARRAY[
        'codenexus_samples', 'codenexus_community', 'codenexus_learning', 'codenexus_teaching'
    ] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = service) THEN
            EXECUTE format('REVOKE SELECT ON public.codenexus_v2_accounts FROM %I', service);
            EXECUTE format('GRANT SELECT (id, role, enabled) ON public.codenexus_v2_accounts TO %I', service);
        END IF;
    END LOOP;
END $$;
