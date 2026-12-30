use std::process::Command;

use codenexus_core::ide::{submit, AuthorizedProblem, JobReceipt, Language};
use codenexus_core::identity::{hash_password, login, AccountRecord};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::runtime::{store::Store, RunResult, TestCase};
use codenexus_teaching::TeachingStore;

const SUM: &str =
    "#include <iostream>\nint main() { int a,b; std::cin >> a >> b; std::cout << a+b << '\\n'; }";

#[test]
#[ignore = "requires an empty PostgreSQL test database and digest-pinned local Docker images"]
fn cpp_runtime_postgres_docker() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut db = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    // Load a subset of the pre-language schema and insert a queued legacy job.
    let schema = include_str!("../src/runtime/schema.sql");
    let legacy = schema
        .split_once("-- Keep C++ tasks outside")
        .expect("legacy schema prefix")
        .0;
    db.batch_execute(legacy).unwrap();
    db.batch_execute(
        "INSERT INTO public.codenexus_v2_problem_versions VALUES
             ('sum', 'one', '[{\"input\":\"2 4\\n\",\"expected\":\"6\\n\"}]');
         INSERT INTO public.codenexus_v2_submissions
             (id, learner_id, problem_id, revision, received_at, source)
         VALUES ('legacy', 'learner', 'sum', 'one', 1, convert_to('print(6)', 'UTF8'));
         INSERT INTO public.codenexus_v2_tasks (submission_id) VALUES ('legacy');",
    )
    .unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store.init().unwrap();
    assert_eq!(store.enabled_judge_languages().unwrap(), ["python3"]);

    let learner = login(
        &AccountRecord {
            id: "learner",
            role: "student",
            enabled: true,
            password_hash: &hash_password("test password").unwrap(),
        },
        "test password",
    )
    .unwrap();
    let formal = |context, id: &str, language, source: &str| {
        submit(
            &learner,
            &AuthorizedProblem::new(
                "sum".into(),
                "two".into(),
                context,
                [Language::Python3, Language::Cpp],
                [],
            )
            .unwrap(),
            JobReceipt::new(id.into(), 42).unwrap(),
            language,
            source.into(),
        )
        .unwrap()
    };
    store
        .publish(
            "sum",
            "two",
            &[
                TestCase {
                    input: "2 4\n".into(),
                    expected: "6\r\n".into(),
                },
                TestCase {
                    input: "10 -3\n".into(),
                    expected: "7".into(),
                },
            ],
        )
        .unwrap();
    let public = |id, source| formal(SubmissionContext::PublicPractice, id, Language::Cpp, source);
    assert!(matches!(
        store
            .enqueue(&public("disabled-public", SUM))
            .unwrap_err()
            .downcast_ref(),
        Some(codenexus_core::ide::IdeError::LanguageDisabled)
    ));
    store.set_cpp_enabled(true).unwrap();
    for (id, source) in [
        ("ac", SUM),
        ("ce", "int main( }"),
        ("tle", "int main() { volatile unsigned i=0; for(;;) ++i; }"),
        ("wa", "#include <iostream>\nint main() { std::cout << 6; }"),
        ("re", "int main() { return 124; }"),
        ("re137", "int main() { return 137; }"),
    ] {
        store.enqueue(&public(id, source)).unwrap();
    }
    store.enqueue(&public("ac", SUM)).unwrap();
    assert!(store
        .enqueue(&formal(
            SubmissionContext::PublicPractice,
            "ac",
            Language::Python3,
            SUM
        ))
        .is_err());

    db.batch_execute(
        "INSERT INTO public.codenexus_v2_assignments
         VALUES ('class', 'homework', 'sum', 'two', 43, '{learner}', '{teacher}');
         INSERT INTO public.codenexus_v2_contests (contest_id, organizer_id, starts_at, ends_at)
         VALUES ('contest', 'teacher', 0, 4102444800);
         INSERT INTO public.codenexus_v2_contest_problems VALUES ('contest', 'sum', 'two');
         INSERT INTO public.codenexus_v2_contest_registrations VALUES ('contest', 'learner');",
    )
    .unwrap();
    let assignment = formal(
        SubmissionContext::ClassAssignment {
            class_id: "class".into(),
            assignment_id: "homework".into(),
        },
        "assignment",
        Language::Cpp,
        SUM,
    );
    store.enqueue_assignment(&learner, &assignment).unwrap();
    let contest = formal(
        SubmissionContext::Contest {
            contest_id: "contest".into(),
        },
        "contest",
        Language::Cpp,
        SUM,
    );
    store.enqueue_contest(&learner, &contest).unwrap();
    store.set_cpp_enabled(false).unwrap();
    store.init().unwrap();
    assert_eq!(store.enabled_judge_languages().unwrap(), ["python3"]);
    assert!(store
        .enqueue_assignment(
            &learner,
            &formal(
                assignment.submission().context().clone(),
                "disabled-assignment",
                Language::Cpp,
                SUM
            )
        )
        .is_err());
    assert!(store
        .enqueue_contest(
            &learner,
            &formal(
                contest.submission().context().clone(),
                "disabled-contest",
                Language::Cpp,
                SUM
            )
        )
        .is_err());
    store.enqueue_assignment(&learner, &assignment).unwrap();
    store.enqueue_contest(&learner, &contest).unwrap();
    store.enqueue_public_batch(&[&public("ac", SUM)]).unwrap();
    let python = formal(
        SubmissionContext::PublicPractice,
        "rolled-back-python",
        Language::Python3,
        "print(6)",
    );
    assert!(store
        .enqueue_public_batch(&[&python, &public("disabled-batch", SUM)])
        .is_err());
    assert!(db.query_opt("SELECT id FROM public.codenexus_v2_submissions WHERE id IN ('rolled-back-python','disabled-batch','disabled-assignment','disabled-contest')", &[]).unwrap().is_none());

    let run_worker = |cpp: bool| {
        let mut worker = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"));
        worker.arg("--drain").env("CODENEXUS_DATABASE_URL", &url);
        if !cpp {
            worker.env_remove("CODENEXUS_CPP_IMAGE");
        }
        assert!(worker.status().unwrap().success());
    };
    run_worker(false);
    assert_eq!(
        store.status(&learner, "legacy").unwrap().unwrap().result,
        Some(RunResult::Accepted)
    );
    assert_eq!(
        store.status(&learner, "ac").unwrap().unwrap().state,
        "queued"
    );
    assert!(store.claim(60).unwrap().is_none());
    let legacy_task_count: i64 = db
        .query_one("SELECT count(*) FROM public.codenexus_v2_tasks", &[])
        .unwrap()
        .get(0);
    assert_eq!(legacy_task_count, 1);

    let queued_board = store
        .contest_scoreboard(&learner, "contest")
        .unwrap()
        .unwrap();
    assert_eq!(queued_board.rows[0].solved, 0);
    run_worker(true);
    for (id, expected) in [
        ("ac", RunResult::Accepted),
        ("ce", RunResult::CompilationError),
        ("tle", RunResult::TimeLimitExceeded),
        ("wa", RunResult::WrongAnswer),
        ("re", RunResult::RuntimeError),
        ("re137", RunResult::RuntimeError),
        ("assignment", RunResult::Accepted),
        ("contest", RunResult::Accepted),
    ] {
        let status = store.status(&learner, id).unwrap().unwrap();
        assert_eq!(status.state, "finished", "{id}");
        assert_eq!(status.result, Some(expected), "{id}");
    }
    let teacher = login(
        &AccountRecord {
            id: "teacher",
            role: "teacher",
            enabled: true,
            password_hash: &hash_password("test password").unwrap(),
        },
        "test password",
    )
    .unwrap();
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let report = teaching
        .assignment_report(&teacher, "class", "homework")
        .unwrap()
        .unwrap();
    assert_eq!(
        report.learners[0]
            .on_time
            .as_ref()
            .unwrap()
            .score_basis_points,
        10_000
    );
    let finished_board = store
        .contest_scoreboard(&learner, "contest")
        .unwrap()
        .unwrap();
    assert_eq!(finished_board.rows[0].solved, 1);
}
