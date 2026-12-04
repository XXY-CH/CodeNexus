use codenexus_core::{
    ide::Language,
    identity::Role,
    progression::Difficulty,
    runtime::{
        runner::ExecutionLimits,
        store::{catalog::ProblemPublication, PracticeReceipt, PublicProblem, Store},
        RunResult, TestCase,
    },
};
use std::process::Command;

#[test]
#[ignore = "requires dedicated PostgreSQL and local Python/C++ Docker images"]
fn interactive_worker_isolates_the_dialogue_and_classifies_failures() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store.set_cpp_enabled(true).unwrap();
    let mut account = |id, role| {
        store.create_account(id, role, "dialogue password").unwrap();
        store
            .open_session(id, "dialogue password")
            .unwrap()
            .principal
    };
    let teacher = account("author", Role::Teacher);
    let student = account("entrant", Role::Student);
    for (id, program) in [
        ("sum", "def interact(data, expected, send_line, read_line):\n send_line(data)\n return read_line() == expected"),
        ("broken", "def interact(*args): raise ValueError('private explanation')"),
    ] {
        let draft = PublicProblem { problem_id:id, revision:"v1", title:"Double", statement:"Reply with twice the integer.", difficulty:Difficulty::Basic, tags:&[], samples:&[] };
        let cases = [TestCase { input:"7".into(), expected:"14".into() }];
        store.save_problem_draft_with_limits(&teacher, draft, &cases, ExecutionLimits::new(700,128).unwrap()).unwrap();
        assert!(store.set_draft_interactor(&student,id,"v1",Some(program)).is_err());
        store.set_draft_interactor(&teacher,id,"v1",Some(program)).unwrap();
        store.publish_problem_draft(&teacher,id,"v1",ProblemPublication::PublicNow).unwrap();
        let public = serde_json::to_string(&store.public_problem(id).unwrap()).unwrap();
        assert!(!public.contains("interactor") && !public.contains("private explanation"));
    }
    let mut receipts = vec![];
    for (id, key, language, source, expected) in [
        (
            "sum",
            "python",
            Language::Python3,
            "print(2 * int(input()), flush=True)",
            RunResult::Accepted,
        ),
        (
            "sum",
            "cpp",
            Language::Cpp,
            "#include <iostream>\nint main(){ int x; std::cin>>x; std::cout << 2*x << std::endl; }",
            RunResult::Accepted,
        ),
        (
            "sum",
            "wrong",
            Language::Python3,
            "input(); print(0, flush=True)",
            RunResult::WrongAnswer,
        ),
        (
            "sum",
            "busy",
            Language::Python3,
            "input()\nwhile True: pass",
            RunResult::TimeLimitExceeded,
        ),
        (
            "sum",
            "memory",
            Language::Python3,
            "input(); data = bytearray(256 * 1024 * 1024)",
            RunResult::MemoryLimitExceeded,
        ),
        (
            "broken",
            "broken",
            Language::Python3,
            "input()",
            RunResult::SystemError,
        ),
    ] {
        let PracticeReceipt::Queued(receipt) = store
            .submit_public_practice(&student, id, "v1", key, language, source)
            .unwrap()
        else {
            panic!("submission rejected")
        };
        receipts.push((receipt, key, expected));
    }
    let run = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--drain")
        .env("CODENEXUS_DATABASE_URL", &url)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(!String::from_utf8_lossy(&run.stderr).contains("private explanation"));
    for (id, key, expected) in receipts {
        assert_eq!(
            store.status(&student, &id).unwrap().unwrap().result,
            Some(expected),
            "{key}"
        );
        let details = store.own_judge_details(&student, &id).unwrap().unwrap();
        assert_eq!(details.cases[0].verdict, Some(expected), "{key}");
        if matches!(key, "python" | "cpp" | "memory") {
            assert!(details.cases[0].elapsed_ms.is_some(), "{key}");
            if std::env::var("CODENEXUS_VERIFY_CASE_MEMORY").is_ok() {
                assert!(details.cases[0].peak_memory_bytes.is_some(), "{key}");
            }
        }
    }
}
