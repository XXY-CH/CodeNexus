use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use codenexus_core::administration::SchoolAdministrators;
use codenexus_core::ide::{submit, AuthorizedProblem, FormalSubmission, JobReceipt, Language};
use codenexus_core::identity::{hash_password, login, AccountRecord, Principal};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::roster::{ClassLabel, ClassRoster, Grade, RosterScope, SchoolRosters};
use codenexus_core::runtime::store::{
    AssignmentDefinition, ContestDefinition, ContestProblem, Store,
};
use codenexus_core::runtime::{RunResult, TestCase};
use codenexus_teaching::TeachingStore;
use postgres::{Client, NoTls, Row};
use serde_json::{json, Value};

const CLASSROOM_COUNT: usize = 300;
const CONTEST_COUNT: usize = 10;
const STUDENTS: usize = 48;
const ENQUEUE_CONNECTIONS: usize = 4;
const PROBLEM: &str = "mixed-double";
const REVISION: &str = "mixed-v1";
const ASSIGNMENT: &str = "mixed-assignment";
const CONTEST: &str = "mixed-contest";

fn connect(url: &str) -> Store {
    Store::connect(url).unwrap_or_else(|_| panic!("could not connect to the test database"))
}

fn wall_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros()
        .try_into()
        .unwrap()
}

fn wait_for(deadline: Instant, message: &str, mut condition: impl FnMut() -> bool) {
    while !condition() {
        assert!(Instant::now() < deadline, "{message}");
        thread::sleep(Duration::from_millis(25));
    }
}

fn instrument(database: &mut Client) {
    let enabled: String = database
        .query_one("SHOW track_commit_timestamp", &[])
        .unwrap()
        .get(0);
    assert_eq!(enabled, "on", "enable PostgreSQL track_commit_timestamp");
    database
        .batch_execute(
            "CREATE TABLE public.mixed_first_lease (
                 submission_id text PRIMARY KEY, leased_at timestamptz NOT NULL
             );
             CREATE FUNCTION public.mixed_record_first_lease() RETURNS trigger LANGUAGE plpgsql
             AS $$
             BEGIN
                 INSERT INTO public.mixed_first_lease VALUES (NEW.submission_id, clock_timestamp());
                 RETURN NEW;
             END;
             $$;
             CREATE TRIGGER mixed_record_first_lease
             AFTER UPDATE OF attempt ON public.codenexus_v2_tasks
             FOR EACH ROW WHEN (OLD.attempt = 0 AND NEW.attempt = 1
                                AND NEW.submission_id LIKE 'mixed-%')
             EXECUTE FUNCTION public.mixed_record_first_lease();",
        )
        .unwrap();
}

fn prepare_submission(
    student: &Principal,
    context: SubmissionContext,
    id: String,
    received_us: i64,
    expected: RunResult,
) -> FormalSubmission {
    let problem = AuthorizedProblem::new(
        PROBLEM.into(),
        REVISION.into(),
        context,
        [Language::Python3],
        [],
    )
    .unwrap();
    submit(
        student,
        &problem,
        JobReceipt::new(id, received_us / 1_000_000).unwrap(),
        Language::Python3,
        match expected {
            RunResult::Accepted => "print(2 * int(input()))",
            RunResult::WrongAnswer => "print(0)",
            _ => unreachable!(),
        }
        .into(),
    )
    .unwrap()
}

fn summary(mut micros: Vec<i64>) -> Value {
    micros.sort_unstable();
    let ms = |value| value as f64 / 1000.0;
    let percentile = |p: usize| ms(micros[(micros.len() * p).div_ceil(100) - 1]);
    json!({
        "samples": micros.len(), "p50": percentile(50), "p95": percentile(95),
        "p99": percentile(99), "max": ms(*micros.last().unwrap()),
    })
}

struct Receipt {
    id: String,
    offset_us: i64,
    student: usize,
    expected: RunResult,
    received_us: i64,
    acknowledged_us: i64,
    ack_us: i64,
}

fn timing_rows(database: &mut Client) -> Vec<Row> {
    database
        .query(
            "SELECT task.submission_id, task.attempt, task.result, task.lease_until IS NULL,
                    (extract(epoch from task.queued_at) * 1000000)::bigint,
                    (extract(epoch from lease.leased_at) * 1000000)::bigint,
                    (extract(epoch from pg_xact_commit_timestamp(task.xmin)) * 1000000)::bigint,
                    submission.learner_id, submission.assignment_id, submission.contest_id,
                    submission.contest_official
             FROM public.codenexus_v2_tasks AS task
             JOIN public.mixed_first_lease AS lease USING (submission_id)
             JOIN public.codenexus_v2_submissions AS submission ON submission.id = task.submission_id
             WHERE task.result IS NOT NULL
             ORDER BY task.submission_id",
            &[],
        )
        .unwrap()
}

#[test]
#[ignore = "requires a dedicated benchmark PostgreSQL database and a running judge worker"]
fn mixed_runtime_postgres_worker() {
    let url =
        std::env::var("CODENEXUS_TEST_DATABASE_URL").expect("set CODENEXUS_TEST_DATABASE_URL");
    let path = |name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")));
    let ready = path("CN_MIXED_READY");
    let start = path("CN_MIXED_START");
    let stop = path("CN_MIXED_STOP");
    assert!(
        !start.exists() && !stop.exists(),
        "benchmark signals already exist"
    );

    let mut store = connect(&url);
    store.init().unwrap();
    let mut database = Client::connect(&url, NoTls)
        .unwrap_or_else(|_| panic!("could not connect to the test database"));
    instrument(&mut database);

    let password = "mixed benchmark fixture password";
    let hash = hash_password(password).unwrap();
    let authenticate = |id: &str, role: &str| {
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
    let admin = authenticate("mixed-admin", "admin");
    let teacher = authenticate("mixed-teacher", "teacher");
    store
        .create_account(teacher.id(), teacher.role(), password)
        .unwrap();
    let outsider = authenticate("mixed-outsider", "student");
    let students: Vec<_> = (0..STUDENTS)
        .map(|index| authenticate(&format!("mixed-student-{index:03}"), "student"))
        .collect();
    let scope = RosterScope {
        school_id: "mixed-school".into(),
        academic_year: 2026,
        grade: Grade::G10,
    };
    let label = ClassLabel::Numeric(1);
    let mut grants = SchoolAdministrators::default();
    grants.set_admins(&scope.school_id, [admin.id()]);
    let mut rosters = SchoolRosters::default();
    rosters
        .administer(&admin, &grants, &scope)
        .unwrap()
        .initialize(vec![ClassRoster {
            label,
            students: students.iter().map(|student| student.id().into()).collect(),
            teachers: vec![teacher.id().into()],
        }])
        .unwrap();

    store
        .publish(
            PROBLEM,
            REVISION,
            &[TestCase {
                input: "3\n".into(),
                expected: "6\n".into(),
            }],
        )
        .unwrap();
    store
        .set_legacy_problem_grant(PROBLEM, REVISION, teacher.id(), true)
        .unwrap();
    let anchor = wall_us() / 1_000_000;
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let class_id = teaching
        .publish_assignment(
            &teacher,
            rosters.snapshot(&scope).unwrap(),
            label,
            AssignmentDefinition {
                assignment_id: ASSIGNMENT,
                problem_id: PROBLEM,
                revision: REVISION,
                deadline: anchor + 3600,
            },
        )
        .unwrap();
    store
        .publish_contest(
            &teacher,
            ContestDefinition {
                contest_id: CONTEST,
                starts_at: anchor - 600,
                ends_at: anchor + 3600,
                freeze_at: None,
                problems: &[ContestProblem {
                    problem_id: PROBLEM,
                    revision: REVISION,
                }],
            },
        )
        .unwrap();
    for student in &students {
        store.register_contest(student, CONTEST).unwrap();
    }
    let mut scoreboard_store = connect(&url);
    let initial_board = scoreboard_store
        .contest_scoreboard(&students[0], CONTEST)
        .unwrap()
        .unwrap();
    assert_eq!(initial_board.rows.len(), STUDENTS);
    assert!(initial_board
        .rows
        .iter()
        .all(|row| row.rank == 1 && row.solved == 0));
    assert!(scoreboard_store
        .contest_scoreboard(&outsider, CONTEST)
        .unwrap()
        .is_none());
    let writers: Vec<_> = (0..ENQUEUE_CONNECTIONS).map(|_| connect(&url)).collect();
    let mut contest_store = connect(&url);
    let mut observer = Client::connect(&url, NoTls).unwrap();

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(ready)
        .unwrap();
    wait_for(
        Instant::now() + Duration::from_secs(120),
        "no benchmark start signal",
        || start.exists(),
    );
    let received_us = wall_us();
    let burst_start = Instant::now();
    let deadline = burst_start + Duration::from_secs(900);
    let classroom_context = SubmissionContext::ClassAssignment {
        class_id,
        assignment_id: ASSIGNMENT.into(),
    };
    let barrier = Barrier::new(ENQUEUE_CONNECTIONS + 2);
    let judge_finished = AtomicBool::new(false);

    let (mut classroom, contest, reads, finished, observations, largest_sample_gap_us) =
        thread::scope(|scope| {
            let students = &students;
            let barrier = &barrier;
            let classroom_context = &classroom_context;
            let scoreboard = scope.spawn(|| {
                let mut reads = Vec::new();
                barrier.wait();
                loop {
                    let at = wall_us();
                    let started = Instant::now();
                    let board = scoreboard_store
                        .contest_scoreboard(&students[0], CONTEST)
                        .unwrap()
                        .unwrap();
                    assert_eq!(board.rows.len(), STUDENTS);
                    reads.push((at, started.elapsed().as_micros() as i64));
                    if stop.exists() && judge_finished.load(Ordering::Acquire) {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "benchmark scoreboard interval timed out"
                    );
                    thread::sleep(Duration::from_millis(100).saturating_sub(started.elapsed()));
                }
                reads
            });
            // PostgreSQL wall time in a VM may step. Observe committed states on a
            // single monotonic clock, including short jobs already done by a sample.
            let observe = scope.spawn(move || {
                let mut observed = BTreeMap::<String, (i64, Option<i64>)>::new();
                let mut previous = 0;
                let mut largest_gap = 0;
                loop {
                    let rows = observer.query(
                    "SELECT l.submission_id, t.result IS NOT NULL FROM public.mixed_first_lease l
                     JOIN public.codenexus_v2_tasks t USING (submission_id)", &[]).unwrap();
                    let at = burst_start.elapsed().as_micros() as i64;
                    largest_gap = largest_gap.max(at - previous);
                    previous = at;
                    let mut finished = 0;
                    for row in rows {
                        let entry = observed.entry(row.get(0)).or_insert((at, None));
                        if row.get::<_, bool>(1) {
                            entry.1.get_or_insert(at);
                            finished += 1;
                        }
                    }
                    if finished == CLASSROOM_COUNT + CONTEST_COUNT {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "timed out observing terminal commits"
                    );
                    thread::sleep(Duration::from_millis(20));
                }
                (observed, largest_gap)
            });
            let contest = scope.spawn(move || {
                barrier.wait();
                (0..CONTEST_COUNT)
                    .map(|index| {
                        let id = format!("mixed-contest-{index:03}");
                        let received_us = wall_us();
                        let started = Instant::now();
                        let expected = if index % 2 == 0 {
                            RunResult::Accepted
                        } else {
                            RunResult::WrongAnswer
                        };
                        let formal = prepare_submission(
                            &students[index],
                            SubmissionContext::Contest {
                                contest_id: CONTEST.into(),
                            },
                            id.clone(),
                            received_us,
                            expected,
                        );
                        contest_store
                            .enqueue_contest(&students[index], &formal)
                            .unwrap();
                        let receipt = Receipt {
                            id,
                            offset_us: started.duration_since(burst_start).as_micros() as i64,
                            student: index,
                            expected,
                            received_us,
                            acknowledged_us: wall_us(),
                            ack_us: started.elapsed().as_micros() as i64,
                        };
                        thread::sleep(Duration::from_millis(100));
                        receipt
                    })
                    .collect::<Vec<_>>()
            });
            let writers: Vec<_> = writers
                .into_iter()
                .enumerate()
                .map(|(lane, mut writer)| {
                    scope.spawn(move || {
                        barrier.wait();
                        (lane..CLASSROOM_COUNT)
                            .step_by(ENQUEUE_CONNECTIONS)
                            .map(|index| {
                                let id = format!("mixed-class-{index:03}");
                                let student = index % STUDENTS;
                                let expected = if index % 4 == 0 {
                                    RunResult::WrongAnswer
                                } else {
                                    RunResult::Accepted
                                };
                                let formal = prepare_submission(
                                    &students[student],
                                    classroom_context.clone(),
                                    id.clone(),
                                    received_us,
                                    expected,
                                );
                                writer
                                    .enqueue_assignment(&students[student], &formal)
                                    .unwrap();
                                Receipt {
                                    id,
                                    offset_us: 0,
                                    student,
                                    expected,
                                    received_us,
                                    acknowledged_us: wall_us(),
                                    ack_us: burst_start.elapsed().as_micros() as i64,
                                }
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            let classroom: Vec<_> = writers
                .into_iter()
                .flat_map(|writer| writer.join().unwrap())
                .collect();
            let contest = contest.join().unwrap();
            let (observations, largest_gap) = observe.join().unwrap();
            let finished = timing_rows(&mut database);
            judge_finished.store(true, Ordering::Release);
            (
                classroom,
                contest,
                scoreboard.join().unwrap(),
                finished,
                observations,
                largest_gap,
            )
        });

    assert_eq!(classroom.len(), CLASSROOM_COUNT);
    assert_eq!(contest.len(), CONTEST_COUNT);
    assert_eq!(finished.len(), CLASSROOM_COUNT + CONTEST_COUNT);
    assert!(reads.len() > 1, "need repeated scoreboard reads");
    let final_board = store
        .contest_scoreboard(&teacher, CONTEST)
        .unwrap()
        .unwrap();
    assert_eq!(final_board.rows.len(), STUDENTS);
    assert!(!final_board.frozen);
    for row in &final_board.rows {
        let solved = (0..CONTEST_COUNT)
            .step_by(2)
            .any(|i| students[i].id() == row.learner_id);
        assert_eq!((row.rank, row.solved), if solved { (1, 1) } else { (6, 0) });
        assert_eq!(
            row.penalty_minutes,
            if solved {
                (contest[students
                    .iter()
                    .position(|student| student.id() == row.learner_id)
                    .unwrap()]
                .received_us
                    / 1_000_000
                    - (anchor - 600))
                    / 60
            } else {
                0
            }
        );
    }
    for student in &students {
        assert_eq!(store.public_solved_count(student).unwrap(), 0);
    }

    classroom.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    let mut queue_us = Vec::new();
    let mut terminal_us = Vec::new();
    let mut first_lease_us = i64::MAX;
    let mut last_terminal_us = 0;
    let mut contest_terminal_us = Vec::new();
    let mut per_submission = Vec::new();
    for (receipt, row) in classroom.iter().chain(&contest).zip(finished) {
        let owner = &students[receipt.student];
        assert_eq!(row.get::<_, String>(0), receipt.id);
        assert_eq!(row.get::<_, i64>(1), 1, "attempt for {}", receipt.id);
        assert_eq!(
            row.get::<_, Value>(2),
            json!(receipt.expected),
            "verdict for {}",
            receipt.id
        );
        assert!(row.get::<_, bool>(3), "unreleased lease for {}", receipt.id);
        assert_eq!(row.get::<_, String>(7), owner.id());
        let queued: i64 = row.get(4);
        let leased: i64 = row.get(5);
        let terminal: i64 = row.get(6);
        let (observed_lease, observed_terminal) = observations[&receipt.id];
        let observed_terminal = observed_terminal.unwrap();
        first_lease_us = first_lease_us.min(leased);
        last_terminal_us = last_terminal_us.max(terminal);
        let is_classroom = receipt.id.starts_with("mixed-class-");
        if is_classroom {
            assert_eq!(row.get::<_, Option<&str>>(8), Some(ASSIGNMENT));
            assert_eq!(row.get::<_, Option<&str>>(9), None);
            assert_eq!(row.get::<_, Option<bool>>(10), None);
            queue_us.push((observed_lease - receipt.ack_us).max(0));
            terminal_us.push(observed_terminal);
        } else {
            assert_eq!(row.get::<_, Option<&str>>(8), None);
            assert_eq!(row.get::<_, Option<&str>>(9), Some(CONTEST));
            assert_eq!(row.get::<_, Option<bool>>(10), Some(true));
            contest_terminal_us.push(observed_terminal - receipt.offset_us);
        }
        let status = store.status(owner, &receipt.id).unwrap().unwrap();
        assert_eq!(status.state, "finished");
        assert_eq!(status.result, Some(receipt.expected));
        assert!(store
            .status(&students[(receipt.student + 1) % STUDENTS], &receipt.id)
            .unwrap()
            .is_none());
        per_submission.push(json!({
            "id": receipt.id, "verdict": receipt.expected, "received_us": receipt.received_us,
            "acknowledged_us": receipt.acknowledged_us, "queued_us": queued,
            "first_lease_us": leased, "terminal_commit_us": terminal,
        }));
    }
    database
        .batch_execute(
            "DROP TRIGGER mixed_record_first_lease ON public.codenexus_v2_tasks;
         DROP FUNCTION public.mixed_record_first_lease();
         DROP TABLE public.mixed_first_lease;",
        )
        .unwrap();
    println!(
        "MIXED_RESULT {}",
        json!({
            "classroom": {
                "count": CLASSROOM_COUNT, "accepted": 225, "wrong_answer": 75,
                "enqueue_connections": ENQUEUE_CONNECTIONS,
                "ack_ms": summary(classroom.iter().map(|receipt| receipt.ack_us).collect()),
                "queue_wait_ms": summary(queue_us), "terminal_ms": summary(terminal_us),
            },
            "contest": {
                "count": CONTEST_COUNT, "accepted": 5, "wrong_answer": 5,
                "ack_ms": summary(contest.iter().map(|receipt| receipt.ack_us).collect()),
                "terminal_ms": summary(contest_terminal_us),
            },
            "scoreboard": {
                "reads": reads.len(), "rows": STUDENTS, "errors": 0,
                "latency_ms": summary(reads.iter().map(|(_, latency)| *latency).collect()),
            },
            "window": {
                "classroom_start_us": received_us,
                "classroom_last_ack_us": classroom.iter().map(|receipt| receipt.acknowledged_us).max().unwrap(),
                "contest_start_us": contest.first().unwrap().received_us,
                "contest_last_ack_us": contest.last().unwrap().acknowledged_us,
                "scoreboard_first_us": reads.first().unwrap().0,
                "scoreboard_last_us": reads.last().unwrap().0,
                "first_lease_us": first_lease_us, "last_terminal_us": last_terminal_us,
            },
            "attempts_per_submission": 1, "owner_isolation_checked": CLASSROOM_COUNT + CONTEST_COUNT,
            "max_observation_gap_ms": largest_sample_gap_us as f64 / 1000.0,
            "public_solved_leaks": 0, "submissions": per_submission,
        })
    );
}
