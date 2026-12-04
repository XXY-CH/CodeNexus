use std::sync::Barrier;
use std::thread;

use codenexus_core::ide::Language;
use codenexus_core::identity::{hash_password, login, AccountRecord};
use codenexus_core::runtime::store::{AssignmentReceipt, Store};
use codenexus_core::runtime::TestCase;
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn classroom_receipts_postgres() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    assert!(db
        .query_one(
            "SELECT NOT EXISTS (SELECT FROM public.codenexus_v2_problem_versions)",
            &[],
        )
        .unwrap()
        .get::<_, bool>(0));
    for rev in ["pinned", "newer"] {
        store
            .publish(
                "problem",
                rev,
                &[TestCase {
                    input: String::new(),
                    expected: "42".into(),
                }],
            )
            .unwrap();
    }
    db.batch_execute(
        "INSERT INTO public.codenexus_v2_assignments
            (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
         SELECT class, assignment, 'problem', 'pinned', 0,
                ARRAY['alice','bob'], ARRAY['teacher']
         FROM (VALUES ('a','first'), ('a','second'), ('b','first')) scopes(class, assignment)",
    )
    .unwrap();

    let password = "classroom receipt test password";
    let hash = hash_password(password).unwrap();
    let authenticate = |id, role| {
        login(
            &AccountRecord {
                id,
                enabled: true,
                role,
                password_hash: &hash,
            },
            password,
        )
        .unwrap()
    };
    let alice = authenticate("alice", "student");
    let bob = authenticate("bob", "student");
    let other = authenticate("other", "student");
    let teacher = authenticate("teacher", "teacher");
    let received_at = |db: &mut Client| {
        db.query_one(
            "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
            &[],
        )
        .unwrap()
        .get::<_, i64>(0)
    };
    let before = received_at(&mut db);
    let cpp = Language::Cpp;
    let py = Language::Python3;
    store.set_cpp_enabled(true).unwrap();

    let barrier = Barrier::new(4);
    let receipts = thread::scope(|scope| {
        let workers: Vec<_> = ["source", "source", "source", "different"]
            .into_iter()
            .map(|source| {
                let (url, alice, barrier) = (&url, &alice, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    let mut worker = Store::connect(url).unwrap();
                    worker
                        .submit_assignment(alice, "a", "first", "same", cpp, source)
                        .unwrap()
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    let (id, winning_source) = match &receipts[0] {
        AssignmentReceipt::Queued(id) => {
            assert_eq!(receipts[0], receipts[1]);
            assert_eq!(receipts[0], receipts[2]);
            assert_eq!(receipts[3], AssignmentReceipt::Conflict);
            (id, "source")
        }
        AssignmentReceipt::Conflict => {
            assert_eq!(receipts[1], AssignmentReceipt::Conflict);
            assert_eq!(receipts[2], AssignmentReceipt::Conflict);
            let AssignmentReceipt::Queued(id) = &receipts[3] else {
                panic!("a request must win the race")
            };
            (id, "different")
        }
        other => panic!("unexpected receipt {other:?}"),
    };
    let after = received_at(&mut db);
    let row = db
        .query_one(
            "SELECT s.id, s.problem_id, s.revision, s.received_at,
                    (SELECT count(*) FROM public.codenexus_v2_tasks),
                    (SELECT count(*) FROM public.codenexus_v2_cpp_tasks WHERE submission_id = s.id)
             FROM public.codenexus_v2_submissions s",
            &[],
        )
        .unwrap();
    assert_eq!(row.get::<_, String>(0), *id);
    assert_eq!(row.get::<_, String>(1), "problem");
    assert_eq!(row.get::<_, String>(2), "pinned");
    let first_received_at: i64 = row.get(3);
    assert!((before..=after).contains(&first_received_at));
    assert_eq!(row.get::<_, i64>(4), 0);
    assert_eq!(row.get::<_, i64>(5), 1);

    store.set_cpp_enabled(false).unwrap();
    assert_eq!(
        store
            .submit_assignment(&alice, "a", "first", "same", cpp, winning_source)
            .unwrap(),
        AssignmentReceipt::Queued(id.clone())
    );
    assert_eq!(
        store
            .submit_assignment(&alice, "a", "first", "same", py, winning_source)
            .unwrap(),
        AssignmentReceipt::Conflict
    );
    assert_eq!(
        store
            .submit_assignment(&alice, "a", "first", "new", cpp, winning_source)
            .unwrap(),
        AssignmentReceipt::LanguageDisabled
    );
    assert_eq!(
        store
            .submit_assignment(&alice, "a", "first", "bad key", py, "print(42)")
            .unwrap(),
        AssignmentReceipt::Invalid
    );
    let preserved: bool = db
        .query_one(
            "SELECT count(*) = 1 AND min(received_at) = $1
                 AND (SELECT count(*) FROM public.codenexus_v2_cpp_tasks) = 1
             FROM public.codenexus_v2_submissions",
            &[&first_received_at],
        )
        .unwrap()
        .get(0);
    assert!(preserved);
    for principal in [&other, &teacher] {
        assert_eq!(
            store
                .submit_assignment(principal, "a", "first", "same", cpp, winning_source)
                .unwrap(),
            AssignmentReceipt::NotFound
        );
    }
    for (class, assignment, principal) in [
        ("b", "first", &alice),
        ("a", "second", &alice),
        ("a", "first", &bob),
    ] {
        let receipt = store
            .submit_assignment(principal, class, assignment, "same", py, "print(42)")
            .unwrap();
        let AssignmentReceipt::Queued(distinct_id) = receipt else {
            panic!("each scope must accept its own receipt")
        };
        assert_ne!(&distinct_id, id);
    }
    db.batch_execute(
        "CREATE FUNCTION public.test_reject_python_task() RETURNS trigger LANGUAGE plpgsql
         AS $$ BEGIN RAISE EXCEPTION 'injected task failure'; END; $$;
         CREATE TRIGGER test_reject_python_task BEFORE INSERT ON public.codenexus_v2_tasks
         FOR EACH ROW EXECUTE FUNCTION public.test_reject_python_task()",
    )
    .unwrap();
    assert!(store
        .submit_assignment(&alice, "a", "first", "atomic", py, "print(42)")
        .is_err());
    assert!(!db
        .query_one(
            "SELECT EXISTS (SELECT FROM public.codenexus_v2_submissions
                            WHERE assignment_request_key = 'atomic')",
            &[],
        )
        .unwrap()
        .get::<_, bool>(0));
    db.batch_execute(
        "DROP TRIGGER test_reject_python_task ON public.codenexus_v2_tasks;
         DROP FUNCTION public.test_reject_python_task()",
    )
    .unwrap();
    assert!(matches!(
        store
            .submit_assignment(&alice, "a", "first", "atomic", py, "print(42)")
            .unwrap(),
        AssignmentReceipt::Queued(_)
    ));
}
