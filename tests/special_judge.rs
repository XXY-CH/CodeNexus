use codenexus_core::{
    ide::Language,
    identity::Role,
    progression::Difficulty,
    runtime::{
        store::{catalog::ProblemPublication, PracticeReceipt, PublicProblem, Store},
        RunResult, TestCase,
    },
};
use postgres::{Client, NoTls};
use std::process::Command;

#[test]
#[ignore = "requires dedicated PostgreSQL and local Python/C++ Docker images"]
fn checker_judges_real_worker_output_and_records_checker_failure() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store.set_cpp_enabled(true).unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let mut account = |id, role| {
        let password = "checker test password";
        store.create_account(id, role, password).unwrap();
        store.open_session(id, password).unwrap().principal
    };
    let teacher = account("checker-owner", Role::Teacher);
    let other = account("checker-other", Role::Teacher);
    let student = account("checker-learner", Role::Student);
    let checker = "def check(problem_input, expected, actual):\n    return problem_input == 'permutation' and sorted(actual.split()) == sorted(expected.encode().split())";
    let cases = [TestCase {
        input: "permutation".into(),
        expected: "one two secret".into(),
    }];
    for (id, source) in [
        ("spj", checker),
        (
            "broken",
            "def check(*args): raise RuntimeError('private-diagnostics')",
        ),
        ("slow", "def check(*args):\n    while True: pass"),
    ] {
        let draft = PublicProblem {
            problem_id: id,
            revision: "r1",
            title: "Permutation",
            statement: "Output a valid permutation",
            difficulty: Difficulty::Basic,
            tags: &[],
            samples: &[],
        };
        store.save_problem_draft(&teacher, draft, &cases).unwrap();
        assert!(store
            .set_draft_checker(&other, id, "r1", Some(source))
            .is_err());
        assert!(store
            .set_draft_checker(&student, id, "r1", Some(source))
            .is_err());
        store
            .set_draft_checker(&teacher, id, "r1", Some(source))
            .unwrap();
        store
            .publish_problem_draft(&teacher, id, "r1", ProblemPublication::PublicNow)
            .unwrap();
        assert!(store.set_draft_checker(&teacher, id, "r1", None).is_err());
        assert_eq!(
            store
                .authored_problem_version(&teacher, id, "r1")
                .unwrap()
                .unwrap()
                .checker_source
                .as_deref(),
            Some(source)
        );
        let public = serde_json::to_string(&store.public_problem(id).unwrap().unwrap()).unwrap();
        assert!(!public.contains("def check") && !public.contains("secret"));
    }
    let mut queued = vec![];
    for (id, key, language, source, verdict) in [
        (
            "spj",
            "multiple",
            Language::Python3,
            "print('secret two one')",
            RunResult::Accepted,
        ),
        (
            "spj",
            "cpp",
            Language::Cpp,
            "#include <iostream>\nint main(){std::cout << \"two secret one\";}",
            RunResult::Accepted,
        ),
        (
            "spj",
            "wrong",
            Language::Python3,
            "print('two one')",
            RunResult::WrongAnswer,
        ),
        (
            "broken",
            "bad-checker",
            Language::Python3,
            "print(1)",
            RunResult::SystemError,
        ),
        (
            "broken",
            "failed-learner",
            Language::Python3,
            "raise ValueError()",
            RunResult::RuntimeError,
        ),
        (
            "slow",
            "timeout",
            Language::Python3,
            "print(1)",
            RunResult::SystemError,
        ),
    ] {
        let PracticeReceipt::Queued(receipt) = store
            .submit_public_practice(&student, id, "r1", key, language, source)
            .unwrap()
        else {
            panic!("expected a queued submission")
        };
        queued.push((receipt, verdict));
    }
    let run = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--drain")
        .env("CODENEXUS_DATABASE_URL", &url)
        .output()
        .unwrap();
    assert!(run.status.success());
    let logs = String::from_utf8_lossy(&run.stderr);
    assert!(!logs.contains("private-diagnostics") && !logs.contains("one two secret"));
    for (id, verdict) in queued {
        let status = store.status(&student, &id).unwrap().unwrap();
        assert_eq!(status.result, Some(verdict));
        if verdict == RunResult::SystemError {
            assert_eq!(status.score_basis_points, None);
            let reason: String = db
                .query_one(
                    "SELECT reason FROM codenexus_v2_judge_faults WHERE submission_id=$1",
                    &[&id],
                )
                .unwrap()
                .get(0);
            assert_eq!(reason, "checker_infrastructure");
        }
    }
}
