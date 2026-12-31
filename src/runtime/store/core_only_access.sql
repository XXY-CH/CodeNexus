-- In a dedicated Core database the three domain services use local projections.
DO $$
DECLARE
    service text;
BEGIN
    EXECUTE format('REVOKE CONNECT, TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
    FOREACH service IN ARRAY ARRAY['codenexus_community', 'codenexus_learning', 'codenexus_teaching'] LOOP
        IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = service) THEN
            EXECUTE format('REVOKE CONNECT, TEMPORARY ON DATABASE %I FROM %I', current_database(), service);
            EXECUTE format('REVOKE ALL ON ALL TABLES IN SCHEMA public FROM %I', service);
            EXECUTE format('REVOKE ALL ON ALL SEQUENCES IN SCHEMA public FROM %I', service);
        END IF;
    END LOOP;
END $$;
