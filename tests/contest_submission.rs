use std::{sync::Barrier, thread};

use codenexus_core::{
    ide::Language::{self, Cpp, Python3},
    identity::{hash_password, login, AccountRecord},
    runtime::{
        store::{ContestDefinition, ContestProblem, ContestSubmissionReceipt, Store},
        TestCase,
    },
};
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn contest_submission_persists_first_receipt_and_queues_once() {
    use ContestSubmissionReceipt::{Conflict, LanguageDisabled, NotFound, Queued};
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    store.init().unwrap();
    let db_time = |db: &mut Client| -> i64 {
        db.query_one(
            "SELECT (EXTRACT(EPOCH FROM clock_timestamp()) * 1000000)::bigint",
            &[],
        )
        .unwrap()
        .get(0)
    };
    let now = db_time(&mut db) / 1_000_000;
    let password = "contest submission test password";
    let hash = hash_password(password).unwrap();
    let principal = |id, role| {
        login(
            &AccountRecord {
                id,
                role,
                enabled: true,
                password_hash: &hash,
            },
            password,
        )
        .unwrap()
    };
    let organizer = principal("host", "teacher");
    let learner = principal("learner", "student");
    let peer = principal("peer", "student");
    store
        .create_account(organizer.id(), organizer.role(), password)
        .unwrap();
    let problems = [
        ContestProblem {
            problem_id: "one",
            revision: "fixed",
        },
        ContestProblem {
            problem_id: "two",
            revision: "fixed",
        },
    ];
    for problem in &problems {
        store
            .publish(
                problem.problem_id,
                problem.revision,
                &[TestCase {
                    input: String::new(),
                    expected: "ok".into(),
                }],
            )
            .unwrap();
        store
            .set_legacy_problem_grant(problem.problem_id, problem.revision, organizer.id(), true)
            .unwrap();
    }
    store
        .publish_contest(
            &organizer,
            ContestDefinition {
                contest_id: "cup",
                starts_at: now + 60,
                ends_at: now + 600,
                freeze_at: None,
                problems: &problems,
            },
        )
        .unwrap();
    store.register_contest(&learner, "cup").unwrap();
    let submit = |store: &mut Store, problem, revision, key, language: Language, source| {
        store
            .submit_contest(&learner, "cup", problem, revision, key, language, source)
            .unwrap()
    };
    let official = |store: &mut Store| submit(store, "one", "fixed", "first", Cpp, "int main(){}");
    assert_eq!(official(&mut store), NotFound);
    db.execute(
        "UPDATE public.codenexus_v2_contests SET starts_at = $1 WHERE contest_id = 'cup'",
        &[&(now - 600)],
    )
    .unwrap();
    for denied in [&organizer, &peer] {
        assert_eq!(
            store
                .submit_contest(denied, "cup", "one", "fixed", "first", Python3, "print(1)")
                .unwrap(),
            NotFound
        );
    }
    assert_eq!(
        submit(&mut store, "one", "new", "first", Cpp, "int main(){}"),
        NotFound
    );
    assert_eq!(official(&mut store), LanguageDisabled);
    store.set_cpp_enabled(true).unwrap();

    let ready = Barrier::new(2);
    let before = db_time(&mut db);
    let [first, second] = thread::scope(|scope| {
        let run = || {
            let mut store = Store::connect(&url).unwrap();
            ready.wait();
            official(&mut store)
        };
        let first = scope.spawn(run);
        let second = scope.spawn(run);
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(first, second);
    let Queued {
        ref id,
        received_at_us,
        official: true,
    } = first
    else {
        panic!("expected an official receipt, got {first:?}");
    };
    assert!((before..=db_time(&mut db)).contains(&received_at_us));

    // Move the fixture through the end without sleeping on the database clock.
    db.execute(
        "UPDATE public.codenexus_v2_contests SET ends_at = $1 WHERE contest_id = 'cup'",
        &[&(now - 1)],
    )
    .unwrap();
    store.set_cpp_enabled(false).unwrap();
    assert_eq!(official(&mut store), first);
    for (problem, revision, language, source) in [
        ("two", "fixed", Cpp, "int main(){}"),
        ("one", "new", Cpp, "int main(){}"),
        ("one", "fixed", Python3, "int main(){}"),
        ("one", "fixed", Cpp, "int main(){return 1;}"),
    ] {
        assert_eq!(
            submit(&mut store, problem, revision, "first", language, source),
            Conflict
        );
    }
    assert_eq!(
        submit(&mut store, "one", "fixed", "second", Cpp, "int main(){}"),
        LanguageDisabled
    );
    assert!(matches!(
        submit(&mut store, "one", "fixed", "second", Python3, "print(1)"),
        Queued {
            official: false,
            ..
        }
    ));
    let row = db
        .query_one(
            "SELECT
                (SELECT count(*) FROM public.codenexus_v2_submissions WHERE contest_id = 'cup'),
                (SELECT count(*) FROM public.codenexus_v2_cpp_tasks WHERE submission_id = $1),
                (SELECT count(*) FROM public.codenexus_v2_tasks)",
            &[id],
        )
        .unwrap();
    assert_eq!(
        (
            row.get::<_, i64>(0),
            row.get::<_, i64>(1),
            row.get::<_, i64>(2)
        ),
        (2, 1, 1)
    );
}
