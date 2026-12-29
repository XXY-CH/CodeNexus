use codenexus_core::runtime::store::Store;
use postgres::{Client, NoTls};
use std::process::Command;
use std::sync::{Arc, Barrier};

fn check_results(db: &mut Client, expected: &[(&str, &str)]) {
    let rows = db.query(
        "SELECT submission_id, result FROM public.codenexus_v2_learning_results ORDER BY submission_id",
        &[],
    ).unwrap();
    assert_eq!(rows.len(), expected.len());
    for (row, &(id, verdict)) in rows.iter().zip(expected) {
        assert_eq!(row.get::<_, &str>(0), id);
        assert_eq!(row.get::<_, serde_json::Value>(1), verdict);
    }
}

fn cli(url: &str, args: &[&str]) {
    assert!(Command::new(env!("CARGO_BIN_EXE_codenexus-events"))
        .env("CODENEXUS_DATABASE_URL", url)
        .args(args)
        .status()
        .unwrap()
        .success());
}

fn cli_output(url: &str, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_codenexus-events"))
        .env("CODENEXUS_EVENTS_DATABASE_URL", url)
        .env(
            "CODENEXUS_DATABASE_URL",
            "postgresql://invalid.invalid/unused",
        )
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "events CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn concurrent_delivery_is_idempotent_and_pruning_respects_locks() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let mut observer = Client::connect(&url, NoTls).unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    db.batch_execute("TRUNCATE public.codenexus_v2_outbox RESTART IDENTITY CASCADE")
        .unwrap();
    for index in 0..20 {
        db.execute(
            "INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload)
             VALUES ('submission.judged.v1',$1,1,'{\"verdict\":\"accepted\",\"score_basis_points\":10000}')",
            &[&format!("parallel-{index}")],
        ).unwrap();
    }
    let barrier = Arc::new(Barrier::new(3));
    let workers: Vec<_> = (0..2)
        .map(|_| {
            let worker_url = url.clone();
            let worker_barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut worker = Store::connect(&worker_url).unwrap();
                worker_barrier.wait();
                worker.deliver_judge_events(20).unwrap()
            })
        })
        .collect();
    barrier.wait();
    let delivered: u64 = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .sum();
    assert_eq!(delivered, 20);
    assert_eq!(store.deliver_judge_events(20).unwrap(), 0);

    db.batch_execute(
        "UPDATE public.codenexus_v2_outbox SET published_at=clock_timestamp()-interval '40 days'",
    )
    .unwrap();
    let mut locked = db.transaction().unwrap();
    let locked_id: i64 = locked
        .query(
            "SELECT id FROM public.codenexus_v2_outbox ORDER BY id LIMIT 1 FOR UPDATE",
            &[],
        )
        .unwrap()[0]
        .get(0);
    assert_eq!(store.prune_judge_events(30, 5).unwrap(), 5);
    assert_eq!(
        observer
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_outbox WHERE id=$1",
                &[&locked_id],
            )
            .unwrap()
            .get::<_, i64>(0),
        1,
        "prune must skip an expired row locked by another transaction"
    );
    locked.rollback().unwrap();
    assert_eq!(store.prune_judge_events(30, 5).unwrap(), 5);
    assert_eq!(store.prune_judge_events(30, 20).unwrap(), 10);
    assert_eq!(
        db.query_one("SELECT count(*) FROM public.codenexus_v2_outbox", &[])
            .unwrap()
            .get::<_, i64>(0),
        0
    );

    db.execute(
        "INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload)
         VALUES ('submission.judged.v1','pending-preserved',1,'{\"verdict\":\"accepted\",\"score_basis_points\":10000}')", &[],
    ).unwrap();
    db.batch_execute("UPDATE public.codenexus_v2_outbox SET created_at=clock_timestamp()-interval '90 days' WHERE submission_id='pending-preserved'").unwrap();
    assert_eq!(store.prune_judge_events(30, 20).unwrap(), 0);
    let (pending, age, _) = store.judge_events_status().unwrap();
    assert_eq!(pending, 1);
    assert!(age.unwrap().as_secs() >= 90 * 24 * 60 * 60);
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn events_status_and_prune_cli_report_and_bound_cleanup() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    db.batch_execute(
        r#"
        INSERT INTO public.codenexus_v2_problem_versions(problem_id,revision,cases)
          VALUES ('events-cli','r1','[{"input":"1","expected":"2"}]');
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source)
          VALUES ('cli-backfill','student','events-cli','r1',20,'x');
        INSERT INTO public.codenexus_v2_tasks(submission_id,attempt,result)
          VALUES ('cli-backfill',1,'"accepted"');
        "#,
    )
    .unwrap();
    db.batch_execute("TRUNCATE public.codenexus_v2_outbox RESTART IDENTITY CASCADE")
        .unwrap();
    db.batch_execute(
        "INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload,published_at)
         SELECT 'submission.judged.v1', 'cli-old-' || n, 1,
                '{\"verdict\":\"accepted\",\"score_basis_points\":10000}',
                clock_timestamp()-interval '40 days'
         FROM generate_series(1,3) n;
         INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload,created_at)
         VALUES ('submission.judged.v1','cli-pending',1,
                 '{\"verdict\":\"accepted\",\"score_basis_points\":10000}',
                 clock_timestamp()-interval '90 days')",
    )
    .unwrap();
    let database_name: String = db
        .query_one("SELECT current_database()", &[])
        .unwrap()
        .get(0);
    let database_identifier = format!("\"{}\"", database_name.replace('"', "\"\""));
    db.batch_execute(&format!(
        "CREATE ROLE codenexus_events LOGIN PASSWORD 'events-test';
         GRANT CONNECT ON DATABASE {database_identifier} TO codenexus_events;
         GRANT USAGE ON SCHEMA public TO codenexus_events;
         GRANT SELECT, INSERT, UPDATE, DELETE ON public.codenexus_v2_outbox TO codenexus_events;
         GRANT SELECT, INSERT, UPDATE, DELETE ON public.codenexus_v2_learning_judgments TO codenexus_events;
         GRANT SELECT ON public.codenexus_v2_submissions, public.codenexus_v2_all_tasks TO codenexus_events;
         GRANT USAGE, SELECT ON SEQUENCE public.codenexus_v2_outbox_id_seq TO codenexus_events"
    ))
    .unwrap();
    let role_url = format!(
        "postgres://codenexus_events:events-test@{}",
        url.split_once('@').unwrap().1
    );
    assert_eq!(
        cli_output(&role_url, &["--backfill", "--batch-size", "1"]),
        "backfilled=1\n"
    );

    let status = cli_output(&role_url, &["--status"]);
    assert!(
        status.starts_with("pending=2 oldest_pending_age_seconds="),
        "{status}"
    );
    assert!(
        status.contains(" latest_published_at_unix_seconds="),
        "{status}"
    );
    let oldest_age = status
        .split_once("oldest_pending_age_seconds=")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(oldest_age >= 90 * 24 * 60 * 60);

    assert_eq!(
        cli_output(
            &role_url,
            &["--prune", "--retention-days", "30", "--batch-size", "1"]
        ),
        "pruned=1 retention_days=30 batch_limit=1\n"
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM public.codenexus_v2_outbox WHERE published_at IS NOT NULL",
            &[],
        )
        .unwrap()
        .get::<_, i64>(0),
        2
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM public.codenexus_v2_outbox WHERE published_at IS NULL",
            &[],
        )
        .unwrap()
        .get::<_, i64>(0),
        2
    );
    assert_eq!(
        cli_output(
            &role_url,
            &["--prune", "--retention-days", "30", "--batch-size", "1"]
        ),
        "pruned=1 retention_days=30 batch_limit=1\n"
    );
    assert_eq!(cli_output(&role_url, &["--once"]), "published=2\n");
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM public.codenexus_v2_learning_judgments",
            &[],
        )
        .unwrap()
        .get::<_, i64>(0),
        2
    );
    db.batch_execute("DROP OWNED BY codenexus_events; DROP ROLE codenexus_events")
        .unwrap();
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn delivers_and_reads_judgments_across_rejudges() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    db.batch_execute(r#"
        INSERT INTO public.codenexus_v2_problem_versions(problem_id,revision,cases)
          VALUES ('sum','r1','[{"input":"1","expected":"2"}]');
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source)
          SELECT id,'student','sum','r1',20,'x' FROM unnest(ARRAY['a','b','c']) id;
        INSERT INTO public.codenexus_v2_tasks(submission_id,attempt,result,partial_score)
          VALUES ('a',1,'"wrong_answer"',3500),('b',0,NULL,NULL);
        INSERT INTO public.codenexus_v2_cpp_tasks(submission_id,attempt,result)
          VALUES ('c',3,'"system_error"');
    "#).unwrap();
    let original = [("a", "wrong_answer"), ("c", "system_error")];
    check_results(&mut db, &original);
    cli(&url, &["--backfill", "--batch-size", "1"]);
    cli(&url, &["--backfill"]);
    assert_eq!(store.backfill_judge_events(None, 10).unwrap().1, 0);
    let mut lock = db.transaction().unwrap();
    lock.query_one(
        "SELECT id FROM public.codenexus_v2_outbox WHERE submission_id='a' FOR UPDATE",
        &[],
    )
    .unwrap();
    assert_eq!(store.deliver_judge_events(10).unwrap(), 1);
    lock.rollback().unwrap();
    cli(&url, &["--once", "--batch-size", "1"]);
    assert_eq!(store.deliver_judge_events(10).unwrap(), 0);
    check_results(&mut db, &original);
    assert_eq!(
        db.query_one(
            "SELECT score_basis_points FROM public.codenexus_v2_learning_judgments
             WHERE submission_id='a'",
            &[]
        )
        .unwrap()
        .get::<_, i16>(0),
        3500
    );
    db.batch_execute(r#"
        UPDATE public.codenexus_v2_tasks SET result=NULL, partial_score=NULL, lease_until='-infinity' WHERE submission_id='a';
        INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload)
          VALUES ('submission.judgment_revoked.v1','a',1,'{"submission_id":"a","attempt":1}');
    "#).unwrap();
    check_results(&mut db, &[("c", "system_error")]);
    db.batch_execute(r#"
        UPDATE public.codenexus_v2_tasks SET attempt=2, result='"accepted"', lease_until=NULL WHERE submission_id='a';
    "#).unwrap();
    assert_eq!(store.backfill_judge_events(None, 10).unwrap().1, 1);
    let latest = [("a", "accepted"), ("c", "system_error")];
    check_results(&mut db, &latest);
    cli(&url, &["--once", "--batch-size", "1"]);
    assert!(db
        .query_one(
            "SELECT revoked AND verdict IS NULL AND score_basis_points IS NULL
         FROM public.codenexus_v2_learning_judgments WHERE submission_id='a'",
            &[]
        )
        .unwrap()
        .get::<_, bool>(0));
    check_results(&mut db, &latest);
    // Replay the old completion after its tombstone, then deliver a newer attempt.
    assert_eq!(
        db.execute(
            "UPDATE public.codenexus_v2_outbox SET published_at=NULL
         WHERE published_at IS NOT NULL AND submission_id='a' AND attempt=1
           AND event_type='submission.judged.v1'",
            &[]
        )
        .unwrap(),
        1
    );
    assert_eq!(store.deliver_judge_events(1).unwrap(), 1);
    assert!(db
        .query_one(
            "SELECT revoked FROM public.codenexus_v2_learning_judgments WHERE submission_id='a'",
            &[]
        )
        .unwrap()
        .get::<_, bool>(0));
    cli(&url, &["--drain"]);
    db.batch_execute("UPDATE public.codenexus_v2_outbox SET published_at=NULL WHERE attempt=1")
        .unwrap();
    assert_eq!(store.deliver_judge_events(10).unwrap(), 2);
    check_results(&mut db, &latest);
    // A failed projection must roll back all acknowledgments in the batch.
    db.batch_execute(
        r#"
        UPDATE public.codenexus_v2_outbox SET published_at=NULL WHERE submission_id='c';
        INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload)
          VALUES ('submission.judged.v1','d',1,'{}'), ('unrelated','a',9,'{}');
    "#,
    )
    .unwrap();
    assert!(store.deliver_judge_events(10).is_err());
    db.batch_execute(r#"
        UPDATE public.codenexus_v2_outbox SET payload='{"verdict":"accepted","score_basis_points":10000}' WHERE submission_id='d';
        INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload)
          VALUES ('submission.judgment_revoked.v1','d',1,'{"submission_id":"d","attempt":1}');
    "#).unwrap();
    assert_eq!(store.deliver_judge_events(10).unwrap(), 3);
    assert_eq!(store.deliver_judge_events(10).unwrap(), 0);
    assert_eq!(
        db.query_one(
            "SELECT event_type FROM public.codenexus_v2_outbox WHERE published_at IS NULL",
            &[]
        )
        .unwrap()
        .get::<_, &str>(0),
        "unrelated"
    );
    check_results(&mut db, &latest);
    // A settled projection is authoritative even if the task is absent.
    db.batch_execute(
        "DELETE FROM public.codenexus_v2_cpp_tasks WHERE submission_id='c';
        UPDATE public.codenexus_v2_outbox SET published_at=NULL WHERE submission_id='d'",
    )
    .unwrap();
    assert_eq!(store.deliver_judge_events(1).unwrap(), 1);
    check_results(&mut db, &latest);
    assert_eq!(store.deliver_judge_events(1).unwrap(), 1);
    check_results(&mut db, &latest);
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn concurrent_delivery_is_idempotent_and_pruning_respects_locks_test() {
    concurrent_delivery_is_idempotent_and_pruning_respects_locks();
}
