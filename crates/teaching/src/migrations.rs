//! Independent versioned schema migrations for `codenexus_teaching`.

use codenexus_core::runtime::Result;
use postgres::Client;

const MIGRATIONS: &[(&str, &str)] = &[("teaching_baseline_v1", include_str!("migrations.sql"))];

pub fn apply(client: &mut Client) -> Result<()> {
    let mut tx = client.transaction()?;
    tx.query_one("SELECT pg_advisory_xact_lock(77410003::bigint)", &[])?;
    tx.batch_execute(
        "CREATE TABLE IF NOT EXISTS public.codenexus_v2_teaching_migrations (
            version BIGINT PRIMARY KEY CHECK (version > 0),
            name TEXT NOT NULL,
            applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )",
    )?;
    let history = tx.query(
        "SELECT version, name FROM public.codenexus_v2_teaching_migrations ORDER BY version",
        &[],
    )?;
    for (index, row) in history.iter().enumerate() {
        let version: i64 = row.try_get(0)?;
        let name: &str = row.try_get(1)?;
        let expected = index as i64 + 1;
        if version != expected || name != MIGRATIONS[index].0 {
            return Err(
                format!("teaching migration mismatch at version {version}: found {name}").into(),
            );
        }
    }
    for (index, &(name, script)) in MIGRATIONS.iter().enumerate().skip(history.len()) {
        tx.batch_execute(script)?;
        let version = index as i64 + 1;
        tx.execute(
            "INSERT INTO public.codenexus_v2_teaching_migrations (version, name) VALUES ($1, $2)",
            &[&version, &name],
        )?;
    }
    tx.batch_execute(
        "DO $$
         DECLARE obj record;
         BEGIN
             IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_teaching') THEN
                 EXECUTE format('REVOKE CONNECT, TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
                 EXECUTE format('GRANT CONNECT ON DATABASE %I TO codenexus_teaching', current_database());
                 EXECUTE 'GRANT USAGE ON SCHEMA public TO codenexus_teaching';
                 FOR obj IN
                     SELECT c.relname, c.relkind
                     FROM pg_catalog.pg_class c
                     JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                     WHERE n.nspname = 'public'
                       AND (
                           c.relname IN (
                               'codenexus_v2_school_rosters', 'codenexus_v2_homework',
                               'codenexus_v2_assignments', 'codenexus_v2_code_annotations',
                               'codenexus_v2_assignment_revisions', 'codenexus_v2_assignment_extensions',
                               'codenexus_v2_grade_appeals', 'codenexus_v2_class_tiers',
                               'codenexus_v2_teaching_outbox', 'codenexus_v2_teaching_notification_outbox',
                               'codenexus_v2_teaching_consumed_events', 'codenexus_v2_teaching_migrations'
                           )
                           OR c.relname LIKE 'codenexus_v2_teaching_proj_%'
                       )
                 LOOP
                     IF obj.relkind IN ('r', 'p') THEN
                         IF obj.relname = 'codenexus_v2_teaching_migrations' THEN
                             EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_teaching', obj.relname);
                         ELSE
                             EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_teaching', obj.relname);
                         END IF;
                     ELSIF obj.relkind = 'v' THEN
                         EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_teaching', obj.relname);
                     END IF;
                 END LOOP;
                 EXECUTE 'GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO codenexus_teaching';
             END IF;
         END $$;",
    )?;
    codenexus_core::runtime::store::secure_outbox_triggers(&mut tx)?;
    tx.commit()?;
    Ok(())
}
