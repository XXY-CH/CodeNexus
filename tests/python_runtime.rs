use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use codenexus_core::ide::{submit, AuthorizedProblem, JobReceipt, Language};
use codenexus_core::identity::{hash_password, login, AccountRecord, Principal};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::runtime::store::Store;
use codenexus_core::runtime::{RunResult, TestCase};

const DATABASE: &str = "CODENEXUS_TEST_DATABASE_URL";
const IMAGE: &str = "CODENEXUS_PYTHON_IMAGE";
const SUM: &str = "print(sum(map(int, input().split())))";
const RECOVERY_ID: &str = "runtime-recovery";
const CLAIM_MARKER: &str = "runtime-recovery-attempt=";

struct TestProcess(Child);

impl Drop for TestProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn connect(url: &str) -> Store {
    Store::connect(url).unwrap_or_else(|_| panic!("could not connect to the test database"))
}

fn student(id: &str, hash: &str) -> Principal {
    login(
        &AccountRecord {
            id,
            role: "student",
            enabled: true,
            password_hash: hash,
        },
        "test password",
    )
    .unwrap()
}

fn wait_until(timeout: Duration, failure: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !ready() {
        assert!(Instant::now() < deadline, "{failure}");
        thread::sleep(Duration::from_millis(25));
    }
}

fn run_worker(url: &str, image: &str) {
    let mut worker = TestProcess(
        Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
            .arg("--once")
            .env("CODENEXUS_DATABASE_URL", url)
            .env(IMAGE, image)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the worker"),
    );
    wait_until(Duration::from_secs(60), "worker did not exit", || {
        let Some(status) = worker.0.try_wait().expect("check worker exit") else {
            return false;
        };
        assert!(status.success(), "worker exited with {status}");
        true
    });
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database and a local Python Docker image"]
fn python_runtime_postgres_docker() {
    let url = std::env::var(DATABASE).expect("set CODENEXUS_TEST_DATABASE_URL");
    let image = std::env::var(IMAGE).expect("set CODENEXUS_PYTHON_IMAGE");
    let mut store = connect(&url);
    store.init().expect("initialize test database");
    let mut database = postgres::Client::connect(&url, postgres::NoTls)
        .unwrap_or_else(|_| panic!("could not connect to the test database"));
    let empty: bool = database
        .query_one(
            "SELECT NOT EXISTS (SELECT FROM public.codenexus_v2_problem_versions)
                AND NOT EXISTS (SELECT FROM public.codenexus_v2_submissions)
                AND NOT EXISTS (SELECT FROM public.codenexus_v2_tasks)",
            &[],
        )
        .unwrap()
        .get(0);
    assert!(empty, "test requires a dedicated empty database");

    let hash = hash_password("test password").unwrap();
    let owner = student("runtime-owner", &hash);
    let other = student("runtime-other", &hash);
    let problem = |context| {
        AuthorizedProblem::new(
            "runtime-sum".into(),
            "first".into(),
            context,
            [Language::Python3, Language::Cpp],
            [],
        )
        .unwrap()
    };
    let public = problem(SubmissionContext::PublicPractice);
    let formal = |problem: &AuthorizedProblem, id: &str, language, source: &str| {
        submit(
            &owner,
            problem,
            JobReceipt::new(id.into(), 42).unwrap(),
            language,
            source.into(),
        )
        .unwrap()
    };
    let python = |id, source| formal(&public, id, Language::Python3, source);
    let cases = [
        TestCase {
            input: "2 4\n".into(),
            expected: "6\r\n".into(),
        },
        TestCase {
            input: "10 -3\n".into(),
            expected: "7".into(),
        },
    ];
    let accepted = python("runtime-ac", SUM);
    assert!(store.enqueue(&accepted).is_err());
    store.publish("runtime-sum", "first", &cases).unwrap();
    store.publish("runtime-sum", "first", &cases).unwrap();
    assert!(store.publish("runtime-sum", "first", &cases[..1]).is_err());
    store
        .publish_public_problem(codenexus_core::runtime::store::PublicProblem {
            problem_id: "runtime-sum",
            revision: "first",
            title: "Sum",
            statement: "Print the sum.",
            difficulty: codenexus_core::progression::Difficulty::Basic,
            tags: &[],
            samples: &[],
        })
        .unwrap();
    for (context, id) in [
        (
            SubmissionContext::ClassAssignment {
                class_id: "class".into(),
                assignment_id: "assignment".into(),
            },
            "runtime-class",
        ),
        (
            SubmissionContext::Contest {
                contest_id: "contest".into(),
            },
            "runtime-contest",
        ),
    ] {
        let restricted = formal(&problem(context), id, Language::Python3, SUM);
        assert!(store.enqueue(&restricted).is_err());
        assert!(store.status(&owner, id).unwrap().is_none());
    }
    store.enqueue(&accepted).unwrap();
    store.enqueue(&accepted).unwrap();
    assert!(store.enqueue(&python("runtime-ac", "print(0)")).is_err());
    assert_eq!(
        store.status(&owner, "runtime-ac").unwrap().unwrap().state,
        "queued"
    );
    assert!(store.status(&other, "runtime-ac").unwrap().is_none());
    assert_eq!(store.public_solved_count(&owner).unwrap(), 0);
    run_worker(&url, &image);
    let status = |store: &mut Store, id| store.status(&owner, id).unwrap().unwrap();
    let completed = status(&mut store, "runtime-ac");
    assert_eq!(completed.state, "finished");
    assert_eq!(completed.revision, "first");
    assert_eq!(completed.result, Some(RunResult::Accepted));
    assert_eq!(completed.score_basis_points, Some(10_000));
    assert_eq!(store.public_solved_count(&owner).unwrap(), 1);
    assert_eq!(store.public_solved_count(&other).unwrap(), 0);
    assert!(store.status(&other, "runtime-ac").unwrap().is_none());
    assert!(store.claim(60).unwrap().is_none());

    for (id, source, expected) in [
        ("runtime-wa", "print(6)", RunResult::WrongAnswer),
        (
            "runtime-spaces",
            "print(str(sum(map(int, input().split()))) + ' ')",
            RunResult::Accepted,
        ),
        (
            "runtime-leading-space",
            "print(' ' + str(sum(map(int, input().split()))))",
            RunResult::WrongAnswer,
        ),
        (
            "runtime-ce",
            "if True print(1)",
            RunResult::CompilationError,
        ),
        (
            "runtime-tle",
            "while True:\n    pass",
            RunResult::TimeLimitExceeded,
        ),
        (
            "runtime-ole",
            "print('x' * 1048576)",
            RunResult::OutputLimitExceeded,
        ),
    ] {
        store.enqueue(&python(id, source)).unwrap();
        run_worker(&url, &image);
        let completed = status(&mut store, id);
        assert_eq!(completed.state, "finished");
        assert_eq!(completed.result, Some(expected), "{id}");
        let points = if expected == RunResult::Accepted {
            10_000
        } else {
            0
        };
        assert_eq!(completed.score_basis_points, Some(points), "{id}");
    }

    let infra_id = "runtime-infra";
    store.enqueue(&python(infra_id, SUM)).unwrap();
    // The worker validates the reference at startup. A missing local image
    // exercises the runtime fault path because the runner uses --pull=never.
    run_worker(
        &url,
        "sha256:0000000000000000000000000000000000000000000000000000000000000000",
    );
    let failed = status(&mut store, infra_id);
    assert_eq!(failed.state, "finished");
    assert_eq!(failed.result, Some(RunResult::SystemError));
    assert_eq!(failed.score_basis_points, None);

    store.enqueue(&python("runtime-race", SUM)).unwrap();
    let start = Barrier::new(2);
    let claim = thread::scope(|scope| {
        let mut contender = connect(&url);
        let race_start = &start;
        let concurrent = scope.spawn(move || {
            race_start.wait();
            contender.claim(60).unwrap()
        });
        start.wait();
        let local = store.claim(60).unwrap();
        let remote = concurrent.join().unwrap();
        assert_ne!(
            local.is_some(),
            remote.is_some(),
            "exactly one worker may claim"
        );
        local.or(remote).unwrap()
    });
    assert_eq!(claim.submission_id, "runtime-race");
    assert_eq!(claim.attempt, 1);
    assert_eq!(claim.case_count, cases.len());
    for (index, case) in cases.iter().enumerate() {
        assert_eq!(&store.claim_case(&claim, index).unwrap(), case);
    }
    assert_eq!(status(&mut store, "runtime-race").state, "running");
    assert!(store.finish(&claim, RunResult::Accepted).unwrap());
    assert!(store.finish(&claim, RunResult::Accepted).unwrap());
    assert!(!store.finish(&claim, RunResult::WrongAnswer).unwrap());
    let completed = status(&mut store, "runtime-race");
    assert_eq!(completed.result, Some(RunResult::Accepted));
    assert_eq!(completed.score_basis_points, Some(10_000));
    assert_eq!(store.public_solved_count(&owner).unwrap(), 1);
    assert!(store.claim(60).unwrap().is_none());

    store.enqueue(&python(RECOVERY_ID, SUM)).unwrap();
    let mut abandoned = TestProcess(
        Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "claim_then_park", "--nocapture"])
            .env("CODENEXUS_TEST_CLAIM_HELPER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start claim helper"),
    );
    let (sender, receiver) = mpsc::channel();
    let stdout = abandoned.0.stdout.take().unwrap();
    let read = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(attempt) = line.strip_prefix(CLAIM_MARKER) {
                let _ = sender.send(attempt.parse::<i64>().unwrap());
                break;
            }
        }
    });
    let attempt = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("helper announced lease");
    abandoned.0.kill().expect("kill claim holder");
    assert!(!abandoned.0.wait().expect("reap claim holder").success());
    read.join().unwrap();
    assert_eq!(attempt, 1);
    wait_until(
        Duration::from_secs(10),
        "abandoned lease did not expire",
        || status(&mut store, RECOVERY_ID).state == "queued",
    );

    let mut stale = claim;
    stale.submission_id = RECOVERY_ID.into();
    stale.attempt = attempt;
    assert!(!store.finish(&stale, RunResult::Accepted).unwrap());
    run_worker(&url, &image);
    assert!(!store.finish(&stale, RunResult::Accepted).unwrap());
    assert_eq!(
        status(&mut store, RECOVERY_ID).result,
        Some(RunResult::Accepted)
    );
    assert_eq!(store.public_solved_count(&owner).unwrap(), 1);
    assert!(store.claim(60).unwrap().is_none());
}

#[test]
#[ignore = "subprocess fixture for python_runtime_postgres_docker"]
fn claim_then_park() {
    if std::env::var_os("CODENEXUS_TEST_CLAIM_HELPER").is_none() {
        return;
    }
    let url = std::env::var(DATABASE).expect("set CODENEXUS_TEST_DATABASE_URL");
    let claim = connect(&url).claim(2).unwrap().expect("claim recovery job");
    assert_eq!(claim.submission_id, RECOVERY_ID);
    println!("{CLAIM_MARKER}{}", claim.attempt);
    thread::park_timeout(Duration::from_secs(15));
}
