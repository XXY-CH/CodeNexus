use codenexus_core::runtime::store::Store;
use postgres::{Client, NoTls};

fn versions(db: &mut Client) -> Vec<i64> {
    db.query(
        "SELECT version FROM public.codenexus_v2_schema_migrations ORDER BY version",
        &[],
    )
    .unwrap()
    .iter()
    .map(|row| row.get(0))
    .collect()
}

// The baseline drops and recreates this trigger every time it runs.
fn case_trigger(db: &mut Client) -> u32 {
    db.query_one(
        "SELECT oid FROM pg_catalog.pg_trigger
         WHERE tgrelid = 'public.codenexus_v2_problem_versions'::regclass
           AND tgname = 'codenexus_v2_index_cases'",
        &[],
    )
    .unwrap()
    .get(0)
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn upgrades_unversioned_database_once_and_rejects_incompatible_history() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    // Force migration 2 to fail after the baseline has been recorded.
    db.batch_execute("CREATE VIEW public.codenexus_v2_outbox AS SELECT true AS occupied")
        .unwrap();
    let mut store = Store::connect(&url).unwrap();
    let error = store.init().unwrap_err();
    let database_error = error.downcast_ref::<postgres::Error>().unwrap();
    assert_eq!(
        database_error.code(),
        Some(&postgres::error::SqlState::DUPLICATE_TABLE)
    );
    let rolled_back: bool = db
        .query_one(
            "SELECT to_regclass('public.codenexus_v2_schema_migrations') IS NULL
            AND to_regclass('public.codenexus_v2_problem_versions') IS NULL",
            &[],
        )
        .unwrap()
        .get(0);
    assert!(rolled_back);

    db.batch_execute(
        "DROP VIEW public.codenexus_v2_outbox;
         CREATE TABLE public.codenexus_v2_judge_languages (
            singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
            cpp_enabled boolean NOT NULL DEFAULT false
         );
         INSERT INTO public.codenexus_v2_judge_languages (cpp_enabled) VALUES (true);",
    )
    .unwrap();

    let mut peer = Store::connect(&url).unwrap();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            peer.init().unwrap();
        });
        start.wait();
        store.init().unwrap();
    });
    assert_eq!(versions(&mut db), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    db.query("SELECT id FROM public.codenexus_v2_outbox LIMIT 0", &[])
        .unwrap();
    db.query(
        "SELECT id FROM public.codenexus_v2_notification_outbox LIMIT 0",
        &[],
    )
    .unwrap();
    db.query(
        "SELECT id FROM public.codenexus_v2_domain_outbox LIMIT 0",
        &[],
    )
    .unwrap();
    let trigger = case_trigger(&mut db);
    db.batch_execute(
        "DROP VIEW public.codenexus_v2_learning_results;
         DROP TABLE public.codenexus_v2_learning_judgments CASCADE;
         DROP INDEX public.codenexus_v2_pending_judgment_by_submission;
         ALTER TABLE public.codenexus_v2_wrong_book DROP COLUMN user_managed;
         INSERT INTO public.codenexus_v2_wrong_book
             (account_id,problem_id,first_failed_at,last_failed_at,notes)
             VALUES ('student','sum',1,2,'keep');
         DELETE FROM public.codenexus_v2_schema_migrations WHERE version IN (6, 7, 8, 9, 10, 11, 12)",
    )
    .unwrap();
    store.init().unwrap();
    let error = store.init_core_only().unwrap_err();
    assert!(error.to_string().contains("dedicated Core database"));
    assert!(db
        .query_one(
            "SELECT user_managed AND notes='keep' FROM public.codenexus_v2_wrong_book
         WHERE account_id='student' AND problem_id='sum'",
            &[]
        )
        .unwrap()
        .get::<_, bool>(0));
    db.query(
        "SELECT submission_id, attempt, revoked, verdict, score_basis_points
         FROM public.codenexus_v2_learning_judgments LIMIT 0",
        &[],
    )
    .unwrap();
    store.init().unwrap();
    assert_eq!(versions(&mut db), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(case_trigger(&mut db), trigger);
    let upgraded = db
        .query_one(
            "SELECT cpp_enabled, pypy3_enabled FROM public.codenexus_v2_judge_languages",
            &[],
        )
        .unwrap();
    assert!(upgraded.get::<_, bool>(0));
    assert!(!upgraded.get::<_, bool>(1));

    db.batch_execute(
        "INSERT INTO public.codenexus_v2_schema_migrations (version, name) VALUES (13, 'future')",
    )
    .unwrap();
    let error = store.init().unwrap_err();
    assert!(error.to_string().contains("unsupported schema version"));
    assert_eq!(
        versions(&mut db),
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]
    );

    db.batch_execute("DELETE FROM public.codenexus_v2_schema_migrations WHERE version IN (1, 13)")
        .unwrap();
    let error = store.init().unwrap_err();
    assert!(error.to_string().contains("schema migration gap"));
    assert_eq!(versions(&mut db), [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    db.batch_execute(
        "INSERT INTO public.codenexus_v2_schema_migrations (version, name) VALUES (1, 'baseline')",
    )
    .unwrap();
    store.init().unwrap();
    assert_eq!(case_trigger(&mut db), trigger);
}
