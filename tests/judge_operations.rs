use codenexus_core::{
    ide::Language,
    identity::{Principal, Role},
    runtime::{
        store::{
            CorrectionContext, CorrectionOutcome, CorrectionRequest, JudgeFault, OperationScope,
            RejudgeOutcome, Store,
        },
        RunResult,
    },
};
use codenexus_teaching::TeachingStore;
use postgres::{Client, NoTls};
use std::time::{Duration, Instant};

fn account(store: &mut Store, id: &str, role: Role) -> Principal {
    store.create_account(id, role, "fixture password").unwrap();
    store
        .open_session(id, "fixture password")
        .unwrap()
        .principal
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn stdio_only_claims_filter_on_effective_revision() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store.listen_for_judge_tasks().unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    db.batch_execute(
        r#"
        INSERT INTO public.codenexus_v2_problem_versions(problem_id,revision,cases,io_mode,io_filename)
            VALUES ('task','file','[{"input":"","expected":""}]','file','data'),
                   ('task','standard','[{"input":"","expected":""}]','stdio',NULL);
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source)
            VALUES ('a','s','task','standard',10,''), ('b','s','task','file',11,'');
        UPDATE public.codenexus_v2_submissions
            SET judge_revision = CASE id WHEN 'a' THEN 'file' ELSE 'standard' END;
        INSERT INTO public.codenexus_v2_tasks(submission_id) VALUES ('a'), ('b');
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,language)
            VALUES ('cpp-file','s','task','file',12,'','cpp'),
                   ('cpp','s','task','standard',13,'','cpp'),
                   ('cpp20','s','task','standard',14,'','cpp20'),
                   ('c11','s','task','standard',15,'','c11'),
                   ('go','s','task','standard',16,'','go');
        INSERT INTO public.codenexus_v2_cpp_tasks(submission_id)
            VALUES ('cpp-file'), ('cpp'), ('cpp20'), ('c11'), ('go');
        "#,
    ).unwrap();
    assert!(store.wait_for_judge_tasks(Duration::from_secs(2)).unwrap());
    assert_eq!(
        store.claim_python_stdio(60).unwrap().unwrap().submission_id,
        "b"
    );
    assert!(store.claim_python_stdio(60).unwrap().is_none());
    let file = store.claim(60).unwrap().unwrap();
    assert_eq!(file.submission_id, "a");
    assert_eq!(file.attempt, 1);
    for (language, id) in [
        (Language::Cpp20, "cpp20"),
        (Language::C11, "c11"),
        (Language::Cpp, "cpp"),
    ] {
        let claim = store.claim_stdio_for(language, 60).unwrap().unwrap();
        assert_eq!(claim.submission_id, id);
        assert_eq!(claim.attempt, 1);
        assert!(store.claim_stdio_for(language, 60).unwrap().is_none());
    }
    let file = store.claim_for(Language::Cpp, 60).unwrap().unwrap();
    assert_eq!(file.submission_id, "cpp-file");
    assert_eq!(file.attempt, 1);
    let go = store.claim_for(Language::Go, 60).unwrap().unwrap();
    assert_eq!(go.submission_id, "go");
    assert_eq!(go.attempt, 1);
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn case_renewal_refuses_a_lease_that_expires_while_waiting_for_a_row_lock() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    db.batch_execute(
        r#"
        INSERT INTO public.codenexus_v2_problem_versions(problem_id,revision,cases)
            VALUES ('lock-test','v','[{"input":"hidden","expected":""}]');
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source)
            VALUES ('lock-test','s','lock-test','v',10,'');
        INSERT INTO public.codenexus_v2_tasks(submission_id) VALUES ('lock-test');
        "#,
    )
    .unwrap();
    let claim = store.claim(3).unwrap().unwrap();
    let mut lock = db.transaction().unwrap();
    let blocker = lock
        .query_one(
            "SELECT pg_backend_pid() FROM public.codenexus_v2_tasks
             WHERE submission_id = 'lock-test' FOR UPDATE",
            &[],
        )
        .unwrap()
        .get::<_, i32>(0);
    std::thread::scope(|scope| {
        let renew = scope.spawn(|| store.renew_and_claim_case(&claim, 60, 0).unwrap());
        let deadline = Instant::now() + Duration::from_secs(2);
        while !lock
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)))",
                &[&blocker],
            )
            .unwrap()
            .get::<_, bool>(0)
        {
            if Instant::now() >= deadline {
                lock.rollback().unwrap();
                panic!("worker did not wait for the lease row lock");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let valid = lock
            .query_one(
                "SELECT lease_until > clock_timestamp() FROM public.codenexus_v2_tasks
                 WHERE submission_id = 'lock-test'",
                &[],
            )
            .unwrap()
            .get::<_, bool>(0);
        lock.query_one(
            "SELECT pg_sleep_until(lease_until + INTERVAL '1 millisecond')
             FROM public.codenexus_v2_tasks WHERE submission_id = 'lock-test'",
            &[],
        )
        .unwrap();
        lock.commit().unwrap();
        assert!(valid, "the renewal must start before expiration");
        assert!(renew.join().unwrap().is_none());
    });
    let current = store.claim(60).unwrap().unwrap();
    assert!(current.attempt > claim.attempt);
    assert!(!store.finish(&claim, RunResult::Accepted).unwrap());
    // A failed outbox write must roll back the verdict and allow the same lease to retry.
    db.batch_execute(
        "ALTER TABLE public.codenexus_v2_outbox ADD CONSTRAINT reject_event CHECK (false)",
    )
    .unwrap();
    assert!(store.finish(&current, RunResult::Accepted).is_err());
    db.batch_execute("ALTER TABLE public.codenexus_v2_outbox DROP CONSTRAINT reject_event")
        .unwrap();
    assert!(store.finish(&current, RunResult::Accepted).unwrap());
    assert!(store.finish(&current, RunResult::Accepted).unwrap());
    let row = db
        .query_one(
            "SELECT event_type, payload FROM public.codenexus_v2_outbox",
            &[],
        )
        .unwrap();
    assert_eq!(row.get::<_, &str>(0), "submission.judged.v1");
    assert_eq!(
        row.get::<_, serde_json::Value>(1),
        serde_json::json!({
            "submission_id": "lock-test", "attempt": current.attempt, "revision": "v",
            "verdict": "accepted", "score_basis_points": 10000
        })
    );
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn rejudges_are_authorized_durable_and_invalidate_previous_scores_and_leases() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let admin = account(&mut store, "ta", Role::Teacher);
    let student = account(&mut store, "s", Role::Student);
    let site = account(&mut store, "ops", Role::Teacher);
    let school = OperationScope::School("中:%");
    let class = "roster:5:中:%:2026:10:1";
    store
        .set_school_admins("中:%", &[admin.id().to_owned()])
        .unwrap();
    store.set_site_operator(site.id(), true).unwrap();
    assert!(store.set_site_operator(student.id(), true).is_err());
    let mut db = Client::connect(&url, NoTls).unwrap();
    db.batch_execute(r#"
        INSERT INTO public.codenexus_v2_problem_versions(problem_id,revision,cases) VALUES ('p','v','[{"input":"","expected":""}]');
        INSERT INTO public.codenexus_v2_public_catalog(problem_id,revision,title,statement,difficulty,tags,samples)
            VALUES ('p','v','P','P','basic','{}','[]');
        INSERT INTO public.codenexus_v2_assignments(class_id,assignment_id,problem_id,revision,deadline,students,teachers)
            VALUES ('roster:5:中:%:2026:10:1','a','p','v',100,ARRAY['s'],ARRAY['ta']),
                   ('roster:5:中:x:2026:10:1','a','p','v',100,ARRAY['s'],ARRAY['ta']);
        INSERT INTO public.codenexus_v2_contests(contest_id,organizer_id,starts_at,ends_at) VALUES ('cup','ta',1,100);
        INSERT INTO public.codenexus_v2_contest_problems VALUES ('cup','p','v');
        INSERT INTO public.codenexus_v2_contest_registrations VALUES ('cup','s');
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,class_id,assignment_id,language) VALUES
            ('class','s','p','v',10,'','roster:5:中:%:2026:10:1','a','cpp'),
            ('foreign','s','p','v',10,'','roster:5:中:x:2026:10:1','a','cpp'),
            ('public','s','p','v',10,'',NULL,NULL,'python3');
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,contest_id,contest_official,contest_received_at_us)
            VALUES ('contest','s','p','v',10,'','cup',true,10000000);
        INSERT INTO public.codenexus_v2_cpp_tasks(submission_id,attempt,result) VALUES ('class',1,'"accepted"'),('foreign',1,'"accepted"');
        INSERT INTO public.codenexus_v2_tasks(submission_id,attempt,result) VALUES ('public',1,'"accepted"'),('contest',1,'"accepted"');
    "#).unwrap();
    for id in ["foreign", "public", "contest", "missing"] {
        assert!(store
            .operational_submission(&admin, school, id)
            .unwrap()
            .is_none());
        assert_eq!(
            store
                .rejudge_submission(&admin, school, id, "scope")
                .unwrap(),
            RejudgeOutcome::NotFound
        );
    }
    assert!(store
        .operational_submission(&student, school, "class")
        .is_err());
    assert!(store
        .rejudge_submission(&admin, OperationScope::Site, "foreign", "key")
        .is_err());
    assert!(store
        .rejudge_submission(&admin, school, "class", " ")
        .is_err());
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let report = |teaching: &mut TeachingStore| {
        teaching
            .assignment_report(&admin, class, "a")
            .unwrap()
            .unwrap()
            .learners
            .remove(0)
    };
    assert_eq!(
        report(&mut teaching).on_time.unwrap().score_basis_points,
        10000
    );
    db.batch_execute(
        "ALTER TABLE public.codenexus_v2_outbox ADD CONSTRAINT reject_event CHECK (false)",
    )
    .unwrap();
    assert!(store
        .rejudge_submission(&admin, school, "class", "r1")
        .is_err());
    assert_eq!(
        report(&mut teaching).on_time.unwrap().score_basis_points,
        10000
    );
    db.batch_execute("ALTER TABLE public.codenexus_v2_outbox DROP CONSTRAINT reject_event")
        .unwrap();
    assert_eq!(
        store
            .rejudge_submission(&admin, school, "class", "r1")
            .unwrap(),
        RejudgeOutcome::Requeued
    );
    assert!(report(&mut teaching).has_pending);
    let old = store.claim_for(Language::Cpp, 60).unwrap().unwrap();
    assert_eq!(
        store
            .operational_submission(&admin, school, "class")
            .unwrap()
            .unwrap()
            .state,
        "running"
    );
    assert_eq!(
        store
            .rejudge_submission(&admin, school, "class", "r2")
            .unwrap(),
        RejudgeOutcome::Requeued
    );
    assert!(!store.renew(&old, 60).unwrap());
    assert!(store.renew_and_claim_case(&old, 60, 0).unwrap().is_none());
    assert!(!store
        .finish_system_error(&old, JudgeFault::CompilerInfrastructure)
        .unwrap());
    let current = store.claim_for(Language::Cpp, 60).unwrap().unwrap();
    assert!(current.attempt > old.attempt);
    assert!(store
        .finish_system_error(&current, JudgeFault::CompilerInfrastructure)
        .unwrap());
    assert!(store
        .finish_system_error(&current, JudgeFault::ExecutionInfrastructure)
        .unwrap());
    assert!(!store.finish(&old, RunResult::Accepted).unwrap());
    assert!(report(&mut teaching).has_system_error);
    assert!(report(&mut teaching).on_time.is_none());
    drop(store);
    let mut store = Store::connect(&url).unwrap();
    let before = store
        .operational_submission(&admin, school, "class")
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            before.state.as_str(),
            before.rejudge_count,
            before.fault_count
        ),
        ("system_error", 2, 1)
    );
    let fault = before.last_fault.unwrap();
    assert_eq!(fault.reason, "compiler_infrastructure");
    assert!(fault.recorded_at.is_some());
    assert_eq!(
        store
            .rejudge_submission(&admin, school, "class", "r2")
            .unwrap(),
        RejudgeOutcome::AlreadyRequested
    );
    assert_eq!(
        store
            .rejudge_submission(&admin, school, "class", "r3")
            .unwrap(),
        RejudgeOutcome::Requeued
    );
    let retry = store.claim_for(Language::Cpp, 60).unwrap().unwrap();
    assert!(store.finish(&retry, RunResult::WrongAnswer).unwrap());
    let events = db
        .query(
            "SELECT attempt, payload FROM public.codenexus_v2_outbox
             WHERE submission_id = 'class' AND event_type = 'submission.judged.v1' ORDER BY attempt",
            &[],
        )
        .unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].get::<_, i64>(0), current.attempt);
    assert_eq!(events[1].get::<_, i64>(0), retry.attempt);
    let failed: serde_json::Value = events[0].get(1);
    assert_eq!(failed["verdict"], "system_error");
    assert!(failed["score_basis_points"].is_null());
    let judged: serde_json::Value = events[1].get(1);
    assert_eq!(judged["verdict"], "wrong_answer");
    assert_eq!(judged["score_basis_points"], 0);
    assert_eq!(report(&mut teaching).on_time.unwrap().score_basis_points, 0);
    assert_eq!(
        store
            .operational_submission(&admin, school, "class")
            .unwrap()
            .unwrap()
            .fault_count,
        1
    );
    assert_eq!(store.public_solved_count(&student).unwrap(), 1);
    let results = std::thread::scope(|scope| {
        let start = std::sync::Arc::new(std::sync::Barrier::new(2));
        let threads: Vec<_> = (0..2)
            .map(|_| {
                let mut worker = Store::connect(&url).unwrap();
                let actor = &site;
                let start = start.clone();
                scope.spawn(move || {
                    start.wait();
                    worker
                        .rejudge_submission(actor, OperationScope::Site, "public", "same")
                        .unwrap()
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(
        results.contains(&RejudgeOutcome::Requeued)
            && results.contains(&RejudgeOutcome::AlreadyRequested)
    );
    assert_eq!(store.public_solved_count(&student).unwrap(), 0);
    let retry = store.claim(60).unwrap().unwrap();
    assert!(store.finish(&retry, RunResult::Accepted).unwrap());
    assert_eq!(store.public_solved_count(&student).unwrap(), 1);
    let board = |store: &mut Store| {
        store
            .contest_scoreboard(&admin, "cup")
            .unwrap()
            .unwrap()
            .rows[0]
            .solved
    };
    assert_eq!(board(&mut store), 1);
    store
        .rejudge_submission(&site, OperationScope::Site, "contest", "appeal")
        .unwrap();
    assert_eq!(board(&mut store), 0);
    let retry = store.claim(60).unwrap().unwrap();
    assert!(store.finish(&retry, RunResult::Accepted).unwrap());
    assert_eq!(board(&mut store), 1);
    // Existing data has a verdict but no corresponding fault record. Retrying
    // must keep its unknown timestamp and record the next worker failure once.
    db.execute(
        "UPDATE public.codenexus_v2_tasks SET result='\"system_error\"' WHERE submission_id='public'",
        &[],
    ).unwrap();
    let public = |store: &mut Store| {
        store
            .operational_submission(&site, OperationScope::Site, "public")
            .unwrap()
            .unwrap()
    };
    let legacy = public(&mut store);
    assert_eq!(legacy.fault_count, 1);
    assert!(legacy.last_fault.unwrap().recorded_at.is_none());
    store
        .rejudge_submission(&site, OperationScope::Site, "public", "recover")
        .unwrap();
    let queued = public(&mut store);
    assert_eq!(queued.state, "queued");
    assert_eq!(queued.fault_count, 1);
    assert!(queued.last_fault.unwrap().recorded_at.is_none());
    if cfg!(feature = "docker-reference") {
        let worker = std::process::Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
            .arg("--once")
            .env("CODENEXUS_DATABASE_URL", &url)
            .env("CODENEXUS_PYTHON_IMAGE", "unused")
            .env_remove("CODENEXUS_CPP_IMAGE")
            .env("CODENEXUS_JUDGE_BACKEND", "docker")
            .env("PATH", "")
            .output()
            .unwrap(); // Docker executable unavailable.
        assert!(
            worker.status.success(),
            "{}",
            String::from_utf8_lossy(&worker.stderr)
        );
    } else {
        let claim = store.claim(60).unwrap().unwrap();
        assert_eq!(claim.submission_id, "public");
        assert!(store
            .finish_system_error(&claim, JudgeFault::ExecutionInfrastructure)
            .unwrap());
    }
    let failed = public(&mut store);
    assert_eq!(failed.fault_count, 2);
    assert_eq!(
        failed.last_fault.unwrap().reason,
        "execution_infrastructure"
    );
    // A published judgment may already have left the outbox.
    db.execute(
        "DELETE FROM public.codenexus_v2_outbox
         WHERE submission_id='contest' AND event_type='submission.judged.v1'",
        &[],
    )
    .unwrap();
    for _ in 0..2 {
        store
            .rejudge_contest_submissions(&admin, "cup", None, None)
            .unwrap();
    }
    db.batch_execute(
        r#"INSERT INTO public.codenexus_v2_problem_versions(problem_id,revision,cases)
           VALUES ('p','v2','[{"input":"","expected":""}]');
           INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,language)
           VALUES ('unclaimed','s','p','v',11,'','cpp');
           INSERT INTO public.codenexus_v2_cpp_tasks(submission_id) VALUES ('unclaimed');"#,
    )
    .unwrap();
    let correction = CorrectionRequest {
        context: CorrectionContext::Practice,
        problem_id: "p",
        original_revision: "v",
        expected_judge_revision: "v",
        judge_revision: "v2",
        key: "fix",
    };
    assert_eq!(
        store
            .rejudge_with_correction(&site, OperationScope::Site, correction)
            .unwrap(),
        CorrectionOutcome::Requeued { submissions: 2 }
    );
    let revoked = db
        .query(
            "SELECT submission_id, attempt, payload FROM public.codenexus_v2_outbox
             WHERE event_type='submission.judgment_revoked.v1' ORDER BY id",
            &[],
        )
        .unwrap();
    let expected = [
        ("class", 1),
        ("class", current.attempt),
        ("public", 1),
        ("contest", 1),
        ("public", legacy.attempts),
        ("contest", retry.attempt),
        ("public", failed.attempts),
    ];
    assert_eq!(revoked.len(), expected.len());
    for (row, (id, attempt)) in revoked.iter().zip(expected) {
        assert_eq!(row.get::<_, &str>(0), id);
        assert_eq!(row.get::<_, i64>(1), attempt);
        assert_eq!(
            row.get::<_, serde_json::Value>(2),
            serde_json::json!({"submission_id": id, "attempt": attempt})
        );
    }
    store.set_school_admins("中:%", &[]).unwrap();
    assert!(store
        .rejudge_submission(&admin, school, "class", "r4")
        .is_err());
    store.set_account_enabled(site.id(), false).unwrap();
    assert!(store
        .operational_submission(&site, OperationScope::Site, "contest")
        .is_err());
}
