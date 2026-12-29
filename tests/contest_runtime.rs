use std::process::Command;
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, Instant};

use codenexus_core::ide::{submit, AuthorizedProblem, FormalSubmission, JobReceipt, Language};
use codenexus_core::identity::{hash_password, login, AccountRecord, Principal};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::runtime::store::{ContestDefinition, ContestProblem, Store};
use codenexus_core::runtime::{RunResult, TestCase};
use postgres::{Client, NoTls};

const CONTEST: &str = "fall-cup";
const SUM: &str = "sum";
const DOUBLE: &str = "double";
const REVISION: &str = "first";
const CORRECT: &str = "print(sum(map(int, input().split())))";
const WRONG: &str = "print(0)";

fn connect(url: &str) -> Store {
    Store::connect(url).unwrap_or_else(|_| panic!("could not connect to the test database"))
}

fn db_now(database: &mut Client) -> i64 {
    database
        .query_one(
            "SELECT floor(extract(epoch from clock_timestamp()))::bigint",
            &[],
        )
        .unwrap()
        .get(0)
}

fn next_db_second(database: &mut Client, after: i64) -> i64 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = db_now(database);
        if current > after {
            return current;
        }
        assert!(
            Instant::now() < deadline,
            "the database clock did not advance"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

fn job(
    principal: &Principal,
    context: SubmissionContext,
    problem: &str,
    revision: &str,
    id: &str,
    received_at: i64,
    source: &str,
) -> FormalSubmission {
    let problem = AuthorizedProblem::new(
        problem.into(),
        revision.into(),
        context,
        [Language::Python3],
        [],
    )
    .unwrap();
    submit(
        principal,
        &problem,
        JobReceipt::new(id.into(), received_at).unwrap(),
        Language::Python3,
        source.into(),
    )
    .unwrap()
}

fn run_worker(url: &str, image: &str) {
    let status = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--drain")
        .env("CODENEXUS_DATABASE_URL", url)
        .env("CODENEXUS_PYTHON_IMAGE", image)
        .env("CODENEXUS_WORKER_CONCURRENCY", "2")
        .status()
        .expect("start the worker");
    assert!(status.success(), "worker exited with {status}");
}

fn race(
    url: &str,
    first: impl FnOnce(Store) -> bool + Send,
    second: impl FnOnce(Store) -> bool + Send,
) -> [bool; 2] {
    let ready = Barrier::new(2);
    let first_store = connect(url);
    let second_store = connect(url);
    thread::scope(|scope| {
        let ready = &ready;
        let first = scope.spawn(move || {
            ready.wait();
            first(first_store)
        });
        let second = scope.spawn(move || {
            ready.wait();
            second(second_store)
        });
        [first.join().unwrap(), second.join().unwrap()]
    })
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database and a local Python Docker image"]
fn contest_runtime_postgres_docker() {
    let url =
        std::env::var("CODENEXUS_TEST_DATABASE_URL").expect("set CODENEXUS_TEST_DATABASE_URL");
    let image = std::env::var("CODENEXUS_PYTHON_IMAGE").expect("set CODENEXUS_PYTHON_IMAGE");
    let mut store = connect(&url);
    store.init().unwrap();
    let mut database = Client::connect(&url, NoTls)
        .unwrap_or_else(|_| panic!("could not connect to the test database"));
    let empty: bool = database
        .query_one(
            "SELECT NOT EXISTS (SELECT FROM public.codenexus_v2_problem_versions)
                AND NOT EXISTS (SELECT FROM public.codenexus_v2_submissions)
                AND NOT EXISTS (SELECT FROM public.codenexus_v2_tasks)
                AND NOT EXISTS (SELECT FROM public.codenexus_v2_contests)",
            &[],
        )
        .unwrap()
        .get(0);
    assert!(empty, "test requires a dedicated empty database");

    let password = "contest integration test password";
    let hash = hash_password(password).unwrap();
    let principal = |id, role| {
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
    let owner = principal("contest-owner", "teacher");
    store
        .create_account(owner.id(), owner.role(), password)
        .unwrap();
    let teacher = principal("other-teacher", "teacher");
    let admin = principal("contest-admin", "admin");
    let learner = principal("contest-learner", "student");
    let peer = principal("contest-peer", "student");
    let outsider = principal("outside-contest", "student");

    let anchor = db_now(&mut database);
    let starts_at = anchor - 20 * 60;
    let problems = [
        ContestProblem {
            problem_id: SUM,
            revision: REVISION,
        },
        ContestProblem {
            problem_id: DOUBLE,
            revision: REVISION,
        },
    ];
    let definition = || ContestDefinition {
        contest_id: CONTEST,
        starts_at,
        ends_at: anchor + 3600,
        freeze_at: Some(anchor + 1800),
        problems: &problems,
    };
    assert!(store.publish_contest(&owner, definition()).is_err());
    for (problem, revision, expected) in [
        (SUM, REVISION, "6\n"),
        (SUM, "second", "0\n"),
        (DOUBLE, REVISION, "6\n"),
    ] {
        store
            .publish(
                problem,
                revision,
                &[TestCase {
                    input: "2 4\n".into(),
                    expected: expected.into(),
                }],
            )
            .unwrap();
    }
    assert!(store.publish_contest(&learner, definition()).is_err());
    assert!(store.publish_contest(&owner, definition()).is_err());
    for problem in &problems {
        store
            .set_legacy_problem_grant(problem.problem_id, problem.revision, owner.id(), true)
            .unwrap();
    }
    store.publish_contest(&owner, definition()).unwrap();
    store
        .set_legacy_problem_grant(SUM, REVISION, owner.id(), false)
        .unwrap();
    store.publish_contest(&owner, definition()).unwrap();
    assert!(store.publish_contest(&teacher, definition()).is_err());

    for non_student in [&owner, &admin] {
        assert!(store.register_contest(non_student, CONTEST).is_err());
    }
    let register = |mut store: Store| store.register_contest(&learner, CONTEST).is_ok();
    assert_eq!(race(&url, register, register), [true, true]);
    store.register_contest(&peer, CONTEST).unwrap();

    for unauthorized in [&teacher, &outsider] {
        assert!(matches!(
            store.contest_scoreboard(unauthorized, CONTEST),
            Ok(None) | Err(_)
        ));
        assert!(store.unfreeze_contest(unauthorized, CONTEST).is_err());
    }
    assert!(store.unfreeze_contest(&owner, CONTEST).is_err());

    let contest_job = |principal, problem, revision, id, at, source| {
        job(
            principal,
            SubmissionContext::Contest {
                contest_id: CONTEST.into(),
            },
            problem,
            revision,
            id,
            at,
            source,
        )
    };
    let wrong_revision = contest_job(&learner, SUM, "second", "contest-revision", anchor, CORRECT);
    let unauthorized = contest_job(
        &outsider,
        SUM,
        REVISION,
        "contest-outsider",
        anchor,
        CORRECT,
    );
    let wrong_answer = contest_job(&learner, SUM, REVISION, "contest-wa", anchor, WRONG);
    assert!(store.enqueue_contest(&learner, &wrong_revision).is_err());
    assert!(store.enqueue_contest(&outsider, &unauthorized).is_err());
    assert!(store.enqueue_contest(&peer, &wrong_answer).is_err());
    assert!(store.enqueue(&wrong_answer).is_err());

    let enqueue_wrong = |mut store: Store| {
        store.enqueue_contest(&learner, &wrong_answer).unwrap();
        true
    };
    assert_eq!(race(&url, enqueue_wrong, enqueue_wrong), [true, true]);
    let contender_one = contest_job(&peer, SUM, REVISION, "contest-conflict", anchor, WRONG);
    let contender_two = contest_job(&peer, SUM, REVISION, "contest-conflict", anchor, "print(1)");
    let [first, second] = race(
        &url,
        |mut store| store.enqueue_contest(&peer, &contender_one).is_ok(),
        |mut store| store.enqueue_contest(&peer, &contender_two).is_ok(),
    );
    assert_ne!(
        first, second,
        "exactly one conflicting submission may persist"
    );
    run_worker(&url, &image);
    assert_eq!(
        store
            .status(&learner, "contest-wa")
            .unwrap()
            .unwrap()
            .result,
        Some(RunResult::WrongAnswer)
    );

    let accepted_at = db_now(&mut database);
    let accepted = contest_job(&learner, SUM, REVISION, "contest-ac", accepted_at, CORRECT);
    store.enqueue_contest(&learner, &accepted).unwrap();
    run_worker(&url, &image);
    let completed = store.status(&learner, "contest-ac").unwrap().unwrap();
    assert_eq!(completed.revision, REVISION);
    assert_eq!(completed.result, Some(RunResult::Accepted));
    assert!(store.status(&peer, "contest-ac").unwrap().is_none());

    let learner_row = |store: &mut Store, viewer: &Principal| {
        let scoreboard = store.contest_scoreboard(viewer, CONTEST).unwrap().unwrap();
        let learner = scoreboard
            .rows
            .iter()
            .find(|row| row.learner_id == learner.id())
            .unwrap();
        assert_eq!(learner.rank, 1);
        (scoreboard.frozen, learner.solved, learner.penalty_minutes)
    };
    let accepted_at: i64 = database
        .query_one(
            "SELECT received_at FROM public.codenexus_v2_submissions WHERE id = 'contest-ac'",
            &[],
        )
        .unwrap()
        .get(0);
    let penalty = (accepted_at - starts_at) / 60 + 20;
    assert_eq!(learner_row(&mut store, &learner), (false, 1, penalty));

    // Move the stored phase boundaries so the test can exercise the database clock.
    database
        .execute(
            "UPDATE public.codenexus_v2_contests SET freeze_at = $2 WHERE contest_id = $1",
            &[&CONTEST, &(accepted_at + 1)],
        )
        .unwrap();
    next_db_second(&mut database, accepted_at);
    let frozen = contest_job(
        &learner,
        DOUBLE,
        REVISION,
        "contest-frozen",
        accepted_at,
        CORRECT,
    );
    store.enqueue_contest(&learner, &frozen).unwrap();
    run_worker(&url, &image);
    assert_eq!(learner_row(&mut store, &peer), (true, 1, penalty));
    let (_, solved, final_penalty) = learner_row(&mut store, &owner);
    assert_eq!(solved, 2);
    let frozen_received_at: i64 = database
        .query_one(
            "SELECT received_at FROM public.codenexus_v2_submissions WHERE id = 'contest-frozen'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(
        final_penalty,
        penalty + (frozen_received_at - starts_at) / 60
    );

    let ends_at = next_db_second(&mut database, frozen_received_at);
    database
        .execute(
            "UPDATE public.codenexus_v2_contests SET ends_at = $2 WHERE contest_id = $1",
            &[&CONTEST, &ends_at],
        )
        .unwrap();
    assert!(store.register_contest(&outsider, CONTEST).is_err());
    store.register_contest(&learner, CONTEST).unwrap();
    store.enqueue_contest(&learner, &frozen).unwrap();
    assert_eq!(learner_row(&mut store, &peer), (true, 1, penalty));
    assert!(store.unfreeze_contest(&peer, CONTEST).is_err());
    store.unfreeze_contest(&owner, CONTEST).unwrap();
    assert_eq!(learner_row(&mut store, &peer), (false, 2, final_penalty));

    let upsolve = contest_job(&peer, SUM, REVISION, "contest-upsolve", anchor, CORRECT);
    store.enqueue_contest(&peer, &upsolve).unwrap();
    run_worker(&url, &image);
    assert_eq!(
        store
            .status(&peer, "contest-upsolve")
            .unwrap()
            .unwrap()
            .result,
        Some(RunResult::Accepted)
    );
    let scoreboard = store.contest_scoreboard(&peer, CONTEST).unwrap().unwrap();
    let row = scoreboard
        .rows
        .iter()
        .find(|row| row.learner_id == peer.id())
        .unwrap();
    assert_eq!(row.solved, 0);
    assert_eq!(row.penalty_minutes, 0);
    assert_eq!(store.public_solved_count(&learner).unwrap(), 0);
    assert_eq!(store.public_solved_count(&peer).unwrap(), 0);

    let public = job(
        &peer,
        SubmissionContext::PublicPractice,
        SUM,
        REVISION,
        "public-ac",
        ends_at,
        CORRECT,
    );
    store.enqueue(&public).unwrap();
    store
        .publish_public_problem(codenexus_core::runtime::store::PublicProblem {
            problem_id: SUM,
            revision: REVISION,
            title: "Sum",
            statement: "Print the sum.",
            difficulty: codenexus_core::progression::Difficulty::Basic,
            tags: &[],
            samples: &[],
        })
        .unwrap();
    run_worker(&url, &image);
    assert_eq!(store.public_solved_count(&peer).unwrap(), 1);
    assert_eq!(learner_row(&mut store, &peer), (false, 2, final_penalty));
    assert!(store.claim(60).unwrap().is_none());
    weighted_ioi_worker(&mut store, &owner, &learner, &url, &image, anchor);
}

fn weighted_ioi_worker(
    store: &mut Store,
    owner: &Principal,
    learner: &Principal,
    url: &str,
    image: &str,
    now: i64,
) {
    use codenexus_core::runtime::store::{ContestFormat, ContestOptions};
    use codenexus_core::runtime::Subtask;
    let problem = "weighted-ioi-problem";
    let contest = "weighted-ioi";
    let cases = ["1", "2"].map(|n| TestCase {
        input: format!("{n}\n"),
        expected: format!("{n}\n"),
    });
    let groups = [3000, 7000].map(|score_basis_points| Subtask {
        case_count: 1,
        score_basis_points,
        depends_on: vec![],
    });
    store
        .publish_judge_package(problem, "first", &cases, Default::default(), &groups)
        .unwrap();
    store
        .set_legacy_problem_grant(problem, "first", owner.id(), true)
        .unwrap();
    store
        .publish_contest_with_options(
            owner,
            ContestDefinition {
                contest_id: contest,
                starts_at: now - 600,
                ends_at: now + 3600,
                freeze_at: None,
                problems: &[ContestProblem {
                    problem_id: problem,
                    revision: "first",
                }],
            },
            ContestOptions {
                format: ContestFormat::Ioi,
                ..Default::default()
            },
        )
        .unwrap();
    store.register_contest(learner, contest).unwrap();
    let receipt = job(
        learner,
        SubmissionContext::Contest {
            contest_id: contest.into(),
        },
        problem,
        "first",
        "only-small-group",
        now,
        "print(1)",
    );
    store.enqueue_contest(learner, &receipt).unwrap();
    run_worker(url, image);
    let status = store.status(learner, "only-small-group").unwrap().unwrap();
    assert_eq!(status.score_basis_points, Some(3000));
    let board = store.contest_scoreboard(learner, contest).unwrap().unwrap();
    assert_eq!(board.rows[0].total_basis_points, Some(3000));
    assert_eq!(
        board.rows[0].problem_basis_points.as_ref().unwrap()[problem],
        3000
    );
}
