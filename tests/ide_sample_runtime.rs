use codenexus_core::{
    ide::{
        run_public_sample, AuthorizedProblem, JobReceipt, Language, PublicSample, PublicSampleJob,
    },
    identity::{hash_password, login, AccountRecord, Principal},
    judging::SubmissionContext,
    runtime::{
        runner::{execute_public_sample, ExecutionLimits},
        RunResult,
    },
};

fn owner() -> Principal {
    let hash = hash_password("sample test password").unwrap();
    login(
        &AccountRecord {
            id: "sample-student",
            role: "student",
            enabled: true,
            password_hash: &hash,
        },
        "sample test password",
    )
    .unwrap()
}

fn job(principal: &Principal, language: Language, source: &str) -> PublicSampleJob {
    let problem = AuthorizedProblem::new(
        "double".into(),
        "r1".into(),
        SubmissionContext::PublicPractice,
        [language],
        [PublicSample::new("example".into(), "3\n".into(), "first\n6\n".into()).unwrap()],
    )
    .unwrap();
    run_public_sample(
        principal,
        &problem,
        JobReceipt::new("sample-trial".into(), 1).unwrap(),
        language,
        source.into(),
        "example",
    )
    .unwrap()
}

#[test]
#[ignore = "requires local Python and digest-pinned C++ Docker images"]
fn trial_executes_both_languages_and_returns_bounded_differences_and_diagnostics() {
    let owner = owner();
    let py = std::env::var("CODENEXUS_PYTHON_IMAGE").unwrap();
    let cpp = std::env::var("CODENEXUS_CPP_IMAGE").unwrap();
    let limits = ExecutionLimits::default();
    for (image, language, correct, wrong, broken, error_text) in [
        (
            &py,
            Language::Python3,
            "print('first'); print(2*int(input()))",
            "print('first'); print(1)",
            "print(\n",
            "SyntaxError",
        ),
        (
            &cpp,
            Language::Cpp,
            "#include <iostream>\nint main(){ int n; std::cin>>n; std::cout<<\"first\\n\"<<2*n; }",
            "#include <cstdio>\nint main(){puts(\"first\\n1\");}",
            "int main(){ ???? }",
            "error:",
        ),
    ] {
        let accepted =
            execute_public_sample(image, &job(&owner, language, correct), limits).unwrap();
        assert_eq!(accepted.result, RunResult::Accepted);
        assert_eq!(accepted.expected.text, "first\n6\n");
        assert_eq!(accepted.actual.unwrap().text.trim_end(), "first\n6");
        assert!(accepted.first_different_line.is_none());
        let mismatch = execute_public_sample(image, &job(&owner, language, wrong), limits).unwrap();
        assert_eq!(mismatch.result, RunResult::WrongAnswer);
        assert_eq!(mismatch.first_different_line, Some(2));
        let failure = execute_public_sample(image, &job(&owner, language, broken), limits).unwrap();
        assert_eq!(failure.result, RunResult::CompilationError);
        assert!(failure.diagnostic.unwrap().text.contains(error_text));
    }
    for (image, lang, src) in [
        (&py, Language::Python3,"data=bytearray(80*1024*1024);print('first\\n6')"),
        (&cpp, Language::Cpp,"#include <cstdio>\n#include <vector>\nint main(){std::vector<char> data(80*1024*1024, 1); return std::fputs(data[0] == 1 ? \"first\\n6\" : \"\", stdout) < 0;}"),
    ] {
        let cap = ExecutionLimits::new(2000, 64).unwrap();
        assert_eq!(execute_public_sample(image,&job(&owner,lang,src),cap).unwrap().result, RunResult::MemoryLimitExceeded);
        assert_eq!(execute_public_sample(image,&job(&owner,lang,src),limits).unwrap().result, RunResult::Accepted);
    }
    let short = ExecutionLimits::new(100, 64).unwrap();
    assert_eq!(
        execute_public_sample(
            &py,
            &job(&owner, Language::Python3, "import time; time.sleep(0.5)"),
            short
        )
        .unwrap()
        .result,
        RunResult::TimeLimitExceeded
    );
    let capped = execute_public_sample(
        &py,
        &job(&owner, Language::Python3, "print('x'*5000)"),
        limits,
    )
    .unwrap()
    .actual
    .unwrap();
    assert!(capped.truncated);
    assert_eq!(capped.text.len(), codenexus_core::ide::MAX_PREVIEW_BYTES);
    assert_eq!(
        execute_public_sample(
            &py,
            &job(&owner, Language::Python3, "print('x'*70000)"),
            limits
        )
        .unwrap()
        .result,
        RunResult::OutputLimitExceeded
    );
}

#[test]
#[ignore = "requires an empty PostgreSQL database and local Python and C++ Docker images"]
fn published_limits_follow_the_revision_into_scoped_trials_and_worker_claims() {
    use codenexus_core::{
        identity::Role,
        progression::Difficulty,
        runtime::{
            store::{
                catalog::ProblemPublication, PracticeReceipt, PublicProblem, SampleRequest, Store,
            },
            TestCase,
        },
    };
    for (time, memory) in [(0, 128), (10001, 128), (50, 15), (50, 513)] {
        assert!(ExecutionLimits::new(time, memory).is_err());
    }
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let py = std::env::var("CODENEXUS_PYTHON_IMAGE").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store.set_cpp_enabled(true).unwrap();
    let teacher_id = "ide-author";
    let learner_id = "ide-learner";
    for (id, role) in [(teacher_id, Role::Teacher), (learner_id, Role::Student)] {
        store
            .create_account(id, role, "sample-test-password")
            .unwrap();
    }
    let teacher = store
        .open_session(teacher_id, "sample-test-password")
        .unwrap()
        .principal;
    let learner = store
        .open_session(learner_id, "sample-test-password")
        .unwrap()
        .principal;
    let demo = [PublicSample::new(
        "demo".into(),
        "public-hello\n".into(),
        "public-hello\n".into(),
    )
    .unwrap()];
    let hidden = [TestCase {
        input: "private-data\n".into(),
        expected: "private-data\n".into(),
    }];
    let short = ExecutionLimits::new(100, 64).unwrap();
    let regular = ExecutionLimits::default();
    let metadata = |revision| PublicProblem {
        problem_id: "ide-timed",
        revision,
        title: "Echo",
        statement: "Echo input",
        difficulty: Difficulty::Basic,
        tags: &[],
        samples: &demo,
    };
    let request = |revision, sample_id| SampleRequest {
        problem_id: "ide-timed",
        revision,
        sample_id,
        language: Language::Python3,
        source: "print(input())".into(),
        receipt: JobReceipt::new("job-demo".into(), 1).unwrap(),
    };
    let scope = SubmissionContext::PublicPractice;
    let enabled = [Language::Python3];
    store
        .save_problem_draft_with_limits(&teacher, metadata("v1"), &hidden, short)
        .unwrap();
    assert_eq!(
        store
            .problem_draft(&teacher, "ide-timed", "v1")
            .unwrap()
            .unwrap()
            .problem
            .limits,
        short
    );
    assert!(store
        .prepare_scoped_sample(&learner, &scope, &enabled, request("v1", "demo"))
        .unwrap()
        .is_none());
    store
        .publish_problem_draft(&teacher, "ide-timed", "v1", ProblemPublication::PublicNow)
        .unwrap();
    assert!(store
        .prepare_scoped_sample(&learner, &scope, &enabled, request("v1", "hidden"))
        .is_err());
    assert!(store
        .prepare_scoped_sample(&learner, &scope, &[], request("v1", "demo"))
        .is_err());
    let trial = store
        .prepare_scoped_sample(&learner, &scope, &enabled, request("v1", "demo"))
        .unwrap()
        .unwrap();
    assert_eq!(trial.limits, short);
    let completed = trial.execute(&py).unwrap();
    store.save_sample_result(&completed).unwrap();
    store.save_sample_result(&completed).unwrap();
    assert!(store.sample_result(&teacher, "job-demo").unwrap().is_none());
    let output = store.sample_result(&learner, "job-demo").unwrap().unwrap();
    assert_eq!(output.result, RunResult::Accepted);
    assert!(!serde_json::to_string(&output)
        .unwrap()
        .contains("private-data"));
    let source = "import time; time.sleep(0.5); print(input())";
    let first = store
        .submit_public_practice(
            &learner,
            "ide-timed",
            "v1",
            "first",
            Language::Python3,
            source,
        )
        .unwrap();
    store
        .save_problem_draft_with_limits(&teacher, metadata("v2"), &hidden, regular)
        .unwrap();
    store
        .publish_problem_draft(&teacher, "ide-timed", "v2", ProblemPublication::PublicNow)
        .unwrap();
    assert!(store
        .prepare_scoped_sample(&learner, &scope, &enabled, request("v1", "demo"))
        .unwrap()
        .is_none());
    let second = store
        .submit_public_practice(
            &learner,
            "ide-timed",
            "v2",
            "second",
            Language::Python3,
            source,
        )
        .unwrap();
    let mut failures = Vec::new();
    for (key, language, source, expected) in [
        ("py-ce", Language::Python3, "print(\n", Some("SyntaxError")),
        (
            "cpp-ce",
            Language::Cpp,
            "int main(){ ???? }",
            Some("error:"),
        ),
        (
            "py-re",
            Language::Python3,
            "import sys; print(input(), file=sys.stderr); raise ValueError()",
            None,
        ),
    ] {
        let PracticeReceipt::Queued(id) = store
            .submit_public_practice(&learner, "ide-timed", "v2", key, language, source)
            .unwrap()
        else {
            panic!("expected a queued submission")
        };
        failures.push((id, expected));
    }
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--drain")
        .env("CODENEXUS_DATABASE_URL", &url)
        .env("CODENEXUS_PYTHON_IMAGE", &py)
        .status()
        .unwrap();
    assert!(run.success());
    store.set_site_operator(teacher_id, true).unwrap();
    for (id, expected) in failures {
        assert!(store
            .own_compilation_diagnostic(&teacher, &id)
            .unwrap()
            .is_none());
        let message = store.own_compilation_diagnostic(&learner, &id).unwrap();
        if let Some(text) = expected {
            let message = message.unwrap();
            assert!(message.text.contains(text));
            assert!(!message.text.contains("private-data"));
            assert!(message.text.len() <= codenexus_core::ide::MAX_PREVIEW_BYTES);
            store
                .rejudge_submission(
                    &teacher,
                    codenexus_core::runtime::store::OperationScope::Site,
                    &id,
                    "recheck",
                )
                .unwrap();
            assert!(store
                .own_compilation_diagnostic(&learner, &id)
                .unwrap()
                .is_none());
        } else {
            assert_eq!(
                store.status(&learner, &id).unwrap().unwrap().result,
                Some(RunResult::RuntimeError)
            );
            assert!(message.is_none());
        }
    }
    for (receipt, result) in [
        (first, RunResult::TimeLimitExceeded),
        (second, RunResult::Accepted),
    ] {
        let PracticeReceipt::Queued(id) = receipt else {
            panic!("expected a queued submission")
        };
        assert_eq!(
            store.status(&learner, &id).unwrap().unwrap().result,
            Some(result)
        );
    }
}
