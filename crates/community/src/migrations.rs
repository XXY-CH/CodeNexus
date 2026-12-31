//! Independent versioned schema migrations for `codenexus_community`.

use codenexus_core::runtime::Result;
use postgres::Client;

const MIGRATIONS: &[(&str, &str)] = &[("community_baseline_v1", include_str!("migrations.sql"))];

pub fn apply(client: &mut Client) -> Result<()> {
    let mut tx = client.transaction()?;
    tx.query_one("SELECT pg_advisory_xact_lock(77410001::bigint)", &[])?;
    tx.batch_execute(
        "CREATE TABLE IF NOT EXISTS public.codenexus_v2_community_migrations (
            version BIGINT PRIMARY KEY CHECK (version > 0),
            name TEXT NOT NULL,
            applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
        )",
    )?;
    let history = tx.query(
        "SELECT version, name FROM public.codenexus_v2_community_migrations ORDER BY version",
        &[],
    )?;
    for (index, row) in history.iter().enumerate() {
        let version: i64 = row.try_get(0)?;
        let name: &str = row.try_get(1)?;
        let expected = index as i64 + 1;
        if version != expected || name != MIGRATIONS[index].0 {
            return Err(
                format!("community migration mismatch at version {version}: found {name}").into(),
            );
        }
    }
    for (index, &(name, script)) in MIGRATIONS.iter().enumerate().skip(history.len()) {
        tx.batch_execute(script)?;
        let version = index as i64 + 1;
        tx.execute(
            "INSERT INTO public.codenexus_v2_community_migrations (version, name) VALUES ($1, $2)",
            &[&version, &name],
        )?;
    }
    // Grant full ownership to codenexus_community role when running in an isolated logical DB.
    tx.batch_execute(
        "DO $$
         DECLARE obj record;
         BEGIN
             IF EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'codenexus_community') THEN
                 EXECUTE format('REVOKE CONNECT, TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
                 EXECUTE format('GRANT CONNECT ON DATABASE %I TO codenexus_community', current_database());
                 EXECUTE 'GRANT USAGE ON SCHEMA public TO codenexus_community';
                 FOR obj IN
                     SELECT c.relname, c.relkind
                     FROM pg_catalog.pg_class c
                     JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                     WHERE n.nspname = 'public'
                       AND (
                           c.relname IN (
                               'codenexus_v2_problem_discussions', 'codenexus_v2_announcements',
                               'codenexus_v2_notifications', 'codenexus_v2_direct_messages',
                               'codenexus_v2_study_groups', 'codenexus_v2_study_group_members',
                               'codenexus_v2_study_group_lists', 'codenexus_v2_user_follows',
                               'codenexus_v2_content_reports', 'codenexus_v2_community_outbox',
                               'codenexus_v2_community_consumed_events',
                               'codenexus_v2_community_migrations'
                           )
                           OR c.relname LIKE 'codenexus_v2_community_proj_%'
                       )
                 LOOP
                     IF obj.relkind IN ('r', 'p') THEN
                         IF obj.relname = 'codenexus_v2_community_migrations' THEN
                             EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_community', obj.relname);
                         ELSE
                             EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE public.%I TO codenexus_community', obj.relname);
                         END IF;
                     ELSIF obj.relkind = 'v' THEN
                         EXECUTE format('GRANT SELECT ON TABLE public.%I TO codenexus_community', obj.relname);
                     END IF;
                 END LOOP;
                 EXECUTE 'GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO codenexus_community';
             END IF;
         END $$;",
    )?;
    codenexus_core::runtime::store::secure_outbox_triggers(&mut tx)?;
    tx.commit()?;
    Ok(())
}
