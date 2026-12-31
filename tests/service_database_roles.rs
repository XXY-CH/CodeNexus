use std::collections::BTreeSet;

use codenexus_contracts::ownership::{lookup_table, TableKind, TABLE_OWNERSHIP};
use codenexus_core::runtime::store::Store;
use postgres::{Client, NoTls};

fn setting(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} is required for this ignored integration test"))
}

const DOMAIN_ROLES: &[&str] = &[
    "codenexus_core",
    "codenexus_samples",
    "codenexus_community",
    "codenexus_learning",
    "codenexus_teaching",
    "codenexus_events",
];

#[test]
#[ignore = "requires a dedicated migrated database and all nine runtime role URLs"]
fn service_roles_have_runtime_access_and_fail_independently() {
    let admin_url = setting("CODENEXUS_TEST_DATABASE_ADMIN_URL");
    let core_url = setting("CODENEXUS_CORE_DATABASE_URL");
    let web_url = setting("CODENEXUS_WEB_DATABASE_URL");
    let worker_url = setting("CODENEXUS_WORKER_DATABASE_URL");
    let status_url = setting("CODENEXUS_STATUS_DATABASE_URL");
    let samples_url = setting("CODENEXUS_SAMPLES_DATABASE_URL");
    let community_url = setting("CODENEXUS_COMMUNITY_DATABASE_URL");
    let learning_url = setting("CODENEXUS_LEARNING_DATABASE_URL");
    let teaching_url = setting("CODENEXUS_TEACHING_DATABASE_URL");
    let events_url = setting("CODENEXUS_EVENTS_DATABASE_URL");
    let mut admin = Client::connect(&admin_url, NoTls).unwrap();

    // A portable restore keeps the complete migration history and loses grants.
    admin
        .batch_execute(
            "REVOKE UPDATE ON public.codenexus_v2_tasks FROM codenexus_worker;
             REVOKE INSERT ON public.codenexus_v2_community_consumed_events FROM codenexus_community;
             GRANT SELECT ON public.codenexus_v2_accounts TO codenexus_samples;",
        )
        .unwrap();
    Store::connect(&admin_url).unwrap().init().unwrap();

    // Every long-running core and feature service must run as a non-superuser without DDL.
    for (url, role) in [
        (&core_url, "codenexus_core"),
        (&web_url, "codenexus_web"),
        (&worker_url, "codenexus_worker"),
        (&status_url, "codenexus_status"),
        (&samples_url, "codenexus_samples"),
        (&community_url, "codenexus_community"),
        (&learning_url, "codenexus_learning"),
        (&teaching_url, "codenexus_teaching"),
        (&events_url, "codenexus_events"),
    ] {
        let mut service = Client::connect(url, NoTls).unwrap();
        let row = service
            .query_one(
                "SELECT current_user,
                        (SELECT rolsuper FROM pg_catalog.pg_roles WHERE rolname = current_user),
                        has_schema_privilege(current_user, 'public', 'CREATE'),
                        has_column_privilege(current_user, 'public.codenexus_v2_accounts', 'password_hash', 'SELECT')",
                &[],
            )
            .unwrap();
        assert_eq!(row.get::<_, String>(0), role);
        assert!(!row.get::<_, bool>(1), "{role} must not be SUPERUSER");
        assert!(
            !row.get::<_, bool>(2),
            "{role} must not have CREATE on public"
        );
        assert_eq!(
            row.get::<_, bool>(3),
            matches!(
                role,
                "codenexus_core" | "codenexus_status" | "codenexus_web"
            ),
            "unexpected password_hash access for {role}"
        );
        assert!(service
            .batch_execute("CREATE TABLE public.codenexus_role_ddl_probe (id integer)")
            .is_err());
    }

    // ── A2: Exhaustive Single-Writer Table Ownership Verification against pg_catalog ──
    let live_tables: BTreeSet<String> = admin
        .query(
            "SELECT c.relname
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = 'public'
               AND c.relname LIKE 'codenexus_v2_%'
               AND c.relkind IN ('r', 'p')
             ORDER BY c.relname",
            &[],
        )
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    let declared_tables: BTreeSet<String> = TABLE_OWNERSHIP
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .filter(|name| {
            !matches!(
                name.as_str(),
                "codenexus_v2_community_migrations"
                    | "codenexus_v2_learning_migrations"
                    | "codenexus_v2_teaching_migrations"
            )
        })
        .collect();
    assert_eq!(
        live_tables, declared_tables,
        "Live PostgreSQL tables drifted from crates/contracts/src/ownership.rs"
    );

    for table in &live_tables {
        let qualified = format!("public.{table}");
        let kind = lookup_table(table).expect("declared table");
        match kind {
            TableKind::Owned(owner) => {
                let mut writers = Vec::new();
                for &role in DOMAIN_ROLES {
                    let row = admin
                        .query_one(
                            "SELECT has_table_privilege($1, $2, 'INSERT'),
                                    has_table_privilege($1, $2, 'UPDATE'),
                                    has_table_privilege($1, $2, 'DELETE')",
                            &[&role, &qualified],
                        )
                        .unwrap();
                    if row.get::<_, bool>(0) || row.get::<_, bool>(1) || row.get::<_, bool>(2) {
                        writers.push(role);
                    }
                }
                if table == "codenexus_v2_schema_migrations" {
                    assert!(
                        writers.is_empty(),
                        "schema_migrations must be read-only for all runtime roles, got {writers:?}"
                    );
                } else {
                    assert_eq!(
                        writers,
                        vec![owner.primary_role()],
                        "table {table} must have single writer {}, found {writers:?}",
                        owner.primary_role()
                    );
                }
            }
            TableKind::OutboxQueue {
                producers,
                consumers,
            } => {
                for &role in DOMAIN_ROLES {
                    let row = admin
                        .query_one(
                            "SELECT has_table_privilege($1, $2, 'INSERT'),
                                    has_table_privilege($1, $2, 'UPDATE'),
                                    has_table_privilege($1, $2, 'DELETE')",
                            &[&role, &qualified],
                        )
                        .unwrap();
                    let (can_ins, can_upd, can_del) = (
                        row.get::<_, bool>(0),
                        row.get::<_, bool>(1),
                        row.get::<_, bool>(2),
                    );
                    let is_consumer = consumers.iter().any(|c| c.primary_role() == role);
                    let is_producer = producers.iter().any(|p| p.primary_role() == role);
                    if is_consumer {
                        assert!(
                            can_upd && can_del,
                            "outbox consumer {role} must be able to UPDATE (FOR UPDATE SKIP LOCKED) and DELETE from {table}"
                        );
                    } else if is_producer {
                        assert!(
                            can_ins && !can_upd && !can_del,
                            "outbox producer {role} must have INSERT-only on {table}, got ({can_ins}, {can_upd}, {can_del})"
                        );
                    } else {
                        assert!(
                            !can_ins && !can_upd && !can_del,
                            "non-participating role {role} must have zero write access on {table}"
                        );
                    }
                }
            }
        }
    }

    // Core strict role cannot read Community/Learning private tables or mutate schema_migrations.
    {
        let mut core = Client::connect(&core_url, NoTls).unwrap();
        let row = core
            .query_one(
                "SELECT has_table_privilege(current_user, 'public.codenexus_v2_accounts', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_code_drafts', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_media_assets', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notification_outbox', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notifications', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notifications', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_direct_messages', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_wrong_book', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_assignments', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_announcements', 'INSERT')",
                &[],
            )
            .unwrap();
        assert!(row.get::<_, bool>(0));
        assert!(row.get::<_, bool>(1));
        assert!(row.get::<_, bool>(2));
        assert!(row.get::<_, bool>(3));
        assert!(!row.get::<_, bool>(4));
        assert!(!row.get::<_, bool>(5));
        assert!(!row.get::<_, bool>(6));
        assert!(!row.get::<_, bool>(7));
        assert!(!row.get::<_, bool>(8));
        assert!(!row.get::<_, bool>(9));
    }

    // Core non-superuser boundaries: worker cannot read accounts/sessions/api_keys/settings
    // or touch codenexus_v2_notifications directly; samples can write only sample_results;
    // status cannot read DMs/reports/settings; web cannot mutate schema_migrations.
    {
        let mut worker = Client::connect(&worker_url, NoTls).unwrap();
        let row = worker
            .query_one(
                "SELECT has_table_privilege(current_user, 'public.codenexus_v2_tasks', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_outbox', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notification_outbox', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notifications', 'INSERT'),
                        has_column_privilege(current_user, 'public.codenexus_v2_contests', 'standings_revision', 'UPDATE'),
                        has_column_privilege(current_user, 'public.codenexus_v2_contests', 'organizer_id', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_accounts', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_sessions', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_api_keys', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_site_settings', 'SELECT')",
                &[],
            )
            .unwrap();
        assert!(row.get::<_, bool>(0));
        assert!(row.get::<_, bool>(1));
        assert!(row.get::<_, bool>(2));
        assert!(!row.get::<_, bool>(3));
        assert!(row.get::<_, bool>(4));
        assert!(!row.get::<_, bool>(5));
        assert!(!row.get::<_, bool>(6));
        assert!(!row.get::<_, bool>(7));
        assert!(!row.get::<_, bool>(8));
        assert!(!row.get::<_, bool>(9));
        let mut worker_store = Store::connect(&worker_url).unwrap();
        worker_store.init().unwrap();
    }
    {
        let mut samples = Client::connect(&samples_url, NoTls).unwrap();
        let row = samples
            .query_one(
                "SELECT has_table_privilege(current_user, 'public.codenexus_v2_sample_results', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_submissions', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_tasks', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_direct_messages', 'SELECT')",
                &[],
            )
            .unwrap();
        assert!(row.get::<_, bool>(0));
        assert!(!row.get::<_, bool>(1));
        assert!(!row.get::<_, bool>(2));
        assert!(!row.get::<_, bool>(3));
    }
    {
        let mut status = Client::connect(&status_url, NoTls).unwrap();
        let row = status
            .query_one(
                "SELECT has_table_privilege(current_user, 'public.codenexus_v2_submissions', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_sessions', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_judge_corrections', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_direct_messages', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_site_settings', 'SELECT')",
                &[],
            )
            .unwrap();
        assert!(row.get::<_, bool>(0));
        assert!(row.get::<_, bool>(1));
        assert!(row.get::<_, bool>(2));
        assert!(!row.get::<_, bool>(3));
        assert!(!row.get::<_, bool>(4));
    }
    {
        let mut web = Client::connect(&web_url, NoTls).unwrap();
        let row = web
            .query_one(
                "SELECT has_table_privilege(current_user, 'public.codenexus_v2_accounts', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_schema_migrations', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_schema_migrations', 'DELETE')",
                &[],
            )
            .unwrap();
        assert!(row.get::<_, bool>(0));
        assert!(row.get::<_, bool>(1));
        assert!(!row.get::<_, bool>(2));
    }

    for (url, role) in [
        (&community_url, "codenexus_community"),
        (&learning_url, "codenexus_learning"),
        (&teaching_url, "codenexus_teaching"),
        (&events_url, "codenexus_events"),
    ] {
        let mut service = Client::connect(url, NoTls).unwrap();
        let privileges = service
            .query_one(
                "SELECT current_user,
                        has_schema_privilege(current_user, 'public', 'CREATE'),
                        has_column_privilege(current_user, 'public.codenexus_v2_accounts', 'id', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_accounts', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_class_tiers', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_problem_discussions', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_outbox', 'UPDATE'),
                        has_table_privilege(current_user, 'public.codenexus_v2_site_settings', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_content_reports', 'SELECT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_content_reports', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_direct_messages', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notifications', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notification_outbox', 'INSERT'),
                        has_table_privilege(current_user, 'public.codenexus_v2_notification_outbox', 'DELETE')",
                &[],
            )
            .unwrap();
        assert_eq!(privileges.get::<_, String>(0), role);
        assert!(!privileges.get::<_, bool>(1));
        assert_eq!(privileges.get::<_, bool>(2), role != "codenexus_events");
        assert!(!privileges.get::<_, bool>(3));
        assert_eq!(privileges.get::<_, bool>(4), role == "codenexus_teaching");
        assert_eq!(privileges.get::<_, bool>(5), role == "codenexus_community");
        assert_eq!(privileges.get::<_, bool>(6), role == "codenexus_events");
        assert!(!privileges.get::<_, bool>(7));
        assert_eq!(privileges.get::<_, bool>(8), role == "codenexus_community");
        assert_eq!(privileges.get::<_, bool>(9), role == "codenexus_community");
        assert_eq!(privileges.get::<_, bool>(10), role == "codenexus_community");
        // Strictly Community alone writes codenexus_v2_notifications!
        assert_eq!(privileges.get::<_, bool>(11), role == "codenexus_community");
        // Teaching appends to notification_outbox; Community & Events drain/relay it.
        assert_eq!(privileges.get::<_, bool>(12), role == "codenexus_teaching");
        assert_eq!(
            privileges.get::<_, bool>(13),
            role == "codenexus_community" || role == "codenexus_events"
        );
    }

    // End-to-end notification_outbox handoff: Teaching inserts, Community drains into notifications.
    {
        let mut teaching = Client::connect(&teaching_url, NoTls).unwrap();
        teaching
            .execute(
                "INSERT INTO public.codenexus_v2_notification_outbox
                     (recipient_id, kind, title, body, link_hash)
                 VALUES ('role-test-student', 'annotation', 'Outbox handoff', 'body', '#test')",
                &[],
            )
            .unwrap();
        assert!(teaching
            .execute(
                "INSERT INTO public.codenexus_v2_notifications
                     (recipient_id, kind, title, body, link_hash)
                 VALUES ('role-test-student', 'annotation', 'Forbidden direct write', '', '')",
                &[],
            )
            .is_err());

        let mut community = Client::connect(&community_url, NoTls).unwrap();
        let drained = community
            .execute(
                "WITH drained AS (
                     DELETE FROM public.codenexus_v2_notification_outbox
                     WHERE id IN (
                         SELECT id FROM public.codenexus_v2_notification_outbox
                         WHERE recipient_id = 'role-test-student'
                         ORDER BY id ASC
                         FOR UPDATE SKIP LOCKED
                     )
                     RETURNING recipient_id, kind, title, body, link_hash, created_at
                 )
                 INSERT INTO public.codenexus_v2_notifications
                     (recipient_id, kind, title, body, link_hash, created_at)
                 SELECT recipient_id, kind, title, body, link_hash, created_at FROM drained",
                &[],
            )
            .unwrap();
        assert_eq!(drained, 1);
        community
            .execute(
                "DELETE FROM public.codenexus_v2_notifications WHERE recipient_id = 'role-test-student'",
                &[],
            )
            .unwrap();
    }

    let mut community = Client::connect(&community_url, NoTls).unwrap();
    let mut transaction = community.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_announcements (title, body, created_by, created_at) VALUES ('role test', 'temporary', 'test', 1)",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    let mut learning = Client::connect(&learning_url, NoTls).unwrap();
    let mut transaction = learning.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_wrong_book (account_id, problem_id, first_failed_at, last_failed_at, last_verdict) VALUES ('role-test', 'p-role-test', 1, 1, 'wrong_answer')",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    let mut teaching = Client::connect(&teaching_url, NoTls).unwrap();
    let mut transaction = teaching.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_class_tiers (class_id, learner_id, tier, updated_by) VALUES ('role-test', 'role-test', 'standard', 'role-test')",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    let mut events = Client::connect(&events_url, NoTls).unwrap();
    let mut transaction = events.transaction().unwrap();
    transaction
        .execute(
            "INSERT INTO public.codenexus_v2_outbox (event_type, submission_id, attempt, payload) VALUES ('role.test', 'role-test', 1, '{}'::jsonb)",
            &[],
        )
        .unwrap();
    transaction.rollback().unwrap();

    admin
        .batch_execute("ALTER ROLE codenexus_community NOLOGIN")
        .unwrap();
    assert!(Client::connect(&community_url, NoTls).is_err());
    assert!(Client::connect(&core_url, NoTls).is_ok());
    assert!(Client::connect(&learning_url, NoTls).is_ok());
    assert!(Client::connect(&teaching_url, NoTls).is_ok());
    assert!(Client::connect(&events_url, NoTls).is_ok());
    admin
        .batch_execute("ALTER ROLE codenexus_community LOGIN")
        .unwrap();
}
