use std::process::Command;
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use codenexus_core::administration::SchoolAdministrators;
use codenexus_core::ide::{submit, AuthorizedProblem, FormalSubmission, JobReceipt, Language};
use codenexus_core::identity::{hash_password, login, AccountRecord, Principal};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::roster::{ClassLabel, ClassRoster, Grade, RosterScope, SchoolRosters};
use codenexus_core::runtime::store::{AssignmentDefinition, Store};
use codenexus_core::runtime::{RunResult, TestCase};
use codenexus_teaching::TeachingStore;

const ASSIGNMENT: &str = "week-1";
const PROBLEM: &str = "sum";
const REVISION: &str = "first";
const SOURCE: &str = "print(sum(map(int, input().split())))";

fn connect(url: &str) -> Store {
    Store::connect(url).unwrap_or_else(|_| panic!("could not connect to the test database"))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

fn run_worker(url: &str, image: &str) {
    let status = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--once")
        .env("CODENEXUS_DATABASE_URL", url)
        .env("CODENEXUS_PYTHON_IMAGE", image)
        .status()
        .expect("start the worker");
    assert!(status.success(), "worker exited with {status}");
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database and a local Python Docker image"]
fn classroom_runtime_postgres_docker() {
    let url =
        std::env::var("CODENEXUS_TEST_DATABASE_URL").expect("set CODENEXUS_TEST_DATABASE_URL");
    let image = std::env::var("CODENEXUS_PYTHON_IMAGE").expect("set CODENEXUS_PYTHON_IMAGE");
    let mut store = connect(&url);
    store.init().unwrap();
    let mut teaching = TeachingStore::connect(&url).unwrap();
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
    drop(database);

    let password = "classroom test password";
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
    let admin = authenticate("admin", "admin");
    let teacher = authenticate("teacher", "teacher");
    store
        .create_account(teacher.id(), teacher.role(), password)
        .unwrap();
    let grade_teacher = authenticate("grade-teacher", "teacher");
    let school_teacher = authenticate("school-teacher", "teacher");
    let unassigned_teacher = authenticate("unassigned-teacher", "teacher");
    let learner = authenticate("learner", "student");
    let absent = authenticate("absent", "student");
    let pending = authenticate("pending", "student");
    let failed = authenticate("failed", "student");
    let other_grade = authenticate("other-grade", "student");
    let other_school = authenticate("other-school", "student");
    let scope = RosterScope {
        school_id: "school-a".into(),
        academic_year: 2026,
        grade: Grade::G10,
    };
    let grade_scope = RosterScope {
        grade: Grade::G11,
        ..scope.clone()
    };
    let school_scope = RosterScope {
        school_id: "school-b".into(),
        ..scope.clone()
    };
    let label = ClassLabel::Numeric(1);
    let mut grants = SchoolAdministrators::default();
    for school in [&scope.school_id, &school_scope.school_id] {
        grants.set_admins(school, [admin.id()]);
    }
    let mut rosters = SchoolRosters::default();
    for (scope, label, teacher, students) in [
        (
            &scope,
            label,
            &teacher,
            vec![&learner, &absent, &pending, &failed],
        ),
        (
            &grade_scope,
            ClassLabel::Elective(1),
            &grade_teacher,
            vec![&other_grade],
        ),
        (&school_scope, label, &school_teacher, vec![&other_school]),
    ] {
        rosters
            .administer(&admin, &grants, scope)
            .unwrap()
            .initialize(vec![ClassRoster {
                label,
                students: students.iter().map(|student| student.id().into()).collect(),
                teachers: vec![teacher.id().into()],
            }])
            .unwrap();
    }

    let snapshot = rosters.snapshot(&scope).unwrap();
    let deadline = now() + 1;
    let definition = |revision| AssignmentDefinition {
        assignment_id: ASSIGNMENT,
        problem_id: PROBLEM,
        revision,
        deadline,
    };
    assert!(teaching
        .publish_assignment(&teacher, snapshot, label, definition(REVISION))
        .is_err());
    store
        .publish(
            PROBLEM,
            REVISION,
            &[TestCase {
                input: "2 4\n".into(),
                expected: "6\n".into(),
            }],
        )
        .unwrap();
    store
        .publish(
            PROBLEM,
            "second",
            &[TestCase {
                input: "2 4\n".into(),
                expected: "0\n".into(),
            }],
        )
        .unwrap();
    assert!(teaching
        .publish_assignment(&teacher, snapshot, label, definition(REVISION))
        .is_err());
    store
        .set_legacy_problem_grant(PROBLEM, REVISION, teacher.id(), true)
        .unwrap();
    for unauthorized in [
        &unassigned_teacher,
        &grade_teacher,
        &school_teacher,
        &learner,
    ] {
        assert!(teaching
            .publish_assignment(unauthorized, snapshot, label, definition(REVISION))
            .is_err());
    }
    let class_id = teaching
        .publish_assignment(&teacher, snapshot, label, definition(REVISION))
        .unwrap();
    store
        .set_legacy_problem_grant(PROBLEM, REVISION, teacher.id(), false)
        .unwrap();
    assert_eq!(
        teaching
            .publish_assignment(&teacher, snapshot, label, definition(REVISION))
            .unwrap(),
        class_id
    );
    assert!(teaching
        .publish_assignment(
            &teacher,
            snapshot,
            label,
            AssignmentDefinition {
                assignment_id: "new-assignment",
                ..definition(REVISION)
            },
        )
        .is_err());
    assert_eq!(snapshot.class_id(label).as_deref(), Some(class_id.as_str()));
    assert!(teaching
        .publish_assignment(&teacher, snapshot, label, definition("second"))
        .is_err());
    let context = SubmissionContext::ClassAssignment {
        class_id: class_id.clone(),
        assignment_id: ASSIGNMENT.into(),
    };
    let formal = |principal: &Principal, context, revision: &str, id: &str, at, source: &str| {
        let problem = AuthorizedProblem::new(
            PROBLEM.into(),
            revision.into(),
            context,
            [Language::Python3],
            [],
        )
        .unwrap();
        submit(
            principal,
            &problem,
            JobReceipt::new(id.into(), at).unwrap(),
            Language::Python3,
            source.into(),
        )
        .unwrap()
    };
    let classroom = |principal: &Principal, id, at, source| {
        formal(principal, context.clone(), REVISION, id, at, source)
    };
    for unauthorized in [&other_grade, &other_school] {
        let job = classroom(unauthorized, "outside", deadline, SOURCE);
        assert!(store.enqueue_assignment(unauthorized, &job).is_err());
    }
    let wrong_version = formal(
        &learner,
        context.clone(),
        "second",
        "wrong-version",
        deadline,
        SOURCE,
    );
    assert!(store.enqueue_assignment(&learner, &wrong_version).is_err());

    let on_time = classroom(&learner, "boundary", deadline, SOURCE);
    assert!(store.enqueue(&on_time).is_err());
    assert!(store.enqueue_assignment(&absent, &on_time).is_err());
    let concurrently_enqueue = |first: &FormalSubmission, second: &FormalSubmission| {
        let ready = Barrier::new(2);
        thread::scope(|scope| {
            let first = scope.spawn(|| {
                let mut store = connect(&url);
                ready.wait();
                store.enqueue_assignment(&learner, first).is_ok()
            });
            let second = scope.spawn(|| {
                let mut store = connect(&url);
                ready.wait();
                store.enqueue_assignment(&learner, second).is_ok()
            });
            [first.join().unwrap(), second.join().unwrap()]
        })
    };
    assert_eq!(concurrently_enqueue(&on_time, &on_time), [true, true]);
    let late = classroom(&learner, "late", deadline + 1, "print(0)");
    let conflicting_late = classroom(&learner, "late", deadline + 1, "print(1)");
    let [accepted_first, accepted_second] = concurrently_enqueue(&late, &conflicting_late);
    assert_ne!(accepted_first, accepted_second);

    drop(store);
    drop(teaching);
    let mut store = connect(&url);
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let report = |teaching: &mut TeachingStore| {
        teaching
            .assignment_report(&teacher, &class_id, ASSIGNMENT)
            .unwrap()
            .unwrap()
    };
    for unauthorized in [
        &unassigned_teacher,
        &grade_teacher,
        &school_teacher,
        &learner,
    ] {
        assert!(teaching
            .assignment_report(unauthorized, &class_id, ASSIGNMENT)
            .unwrap()
            .is_none());
    }
    assert_eq!(report(&mut teaching).deadline, deadline);
    assert!(store.status(&absent, "boundary").unwrap().is_none());
    assert_eq!(
        store.status(&learner, "boundary").unwrap().unwrap().state,
        "queued"
    );

    while now() <= deadline {
        thread::sleep(Duration::from_millis(25));
    }
    let drained = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
        .arg("--drain")
        .env("CODENEXUS_DATABASE_URL", &url)
        .env("CODENEXUS_PYTHON_IMAGE", &image)
        .env("CODENEXUS_WORKER_CONCURRENCY", "2")
        .status()
        .expect("start two concurrent workers");
    assert!(drained.success());
    assert!(store.claim(60).unwrap().is_none());
    assert_eq!(store.public_solved_count(&learner).unwrap(), 0);

    let public = |id| {
        formal(
            &learner,
            SubmissionContext::PublicPractice,
            REVISION,
            id,
            deadline,
            SOURCE,
        )
    };
    assert!(store.enqueue(&public("boundary")).is_err());
    store.enqueue(&public("practice")).unwrap();
    store
        .publish_public_problem(codenexus_core::runtime::store::PublicProblem {
            problem_id: PROBLEM,
            revision: REVISION,
            title: "Sum",
            statement: "Print the sum.",
            difficulty: codenexus_core::progression::Difficulty::Basic,
            tags: &[],
            samples: &[],
        })
        .unwrap();
    let colliding = classroom(&learner, "practice", deadline, SOURCE);
    assert!(store.enqueue_assignment(&learner, &colliding).is_err());
    run_worker(&url, &image);
    assert_eq!(store.public_solved_count(&learner).unwrap(), 1);
    assert_eq!(
        store.status(&learner, "practice").unwrap().unwrap().result,
        Some(RunResult::Accepted)
    );

    let job = classroom(&failed, "failed", deadline, SOURCE);
    store.enqueue_assignment(&failed, &job).unwrap();
    run_worker(&url, "codenexus-classroom-test-missing-image:never-pull");
    let job = classroom(&pending, "pending", deadline, SOURCE);
    store.enqueue_assignment(&pending, &job).unwrap();
    let report = report(&mut teaching);
    assert_eq!(report.revision, REVISION);
    assert_eq!(report.learners.len(), 4);
    let row = |principal: &Principal| {
        report
            .learners
            .iter()
            .find(|row| row.learner_id == principal.id())
            .unwrap()
    };
    let learner = row(&learner);
    assert!(learner.has_submission);
    assert!(!learner.has_pending && !learner.has_system_error);
    let on_time = learner.on_time.as_ref().unwrap();
    assert_eq!(on_time.submission_id, "boundary");
    assert_eq!(on_time.received_at, deadline);
    assert_eq!(on_time.result, RunResult::Accepted);
    assert_eq!(on_time.score_basis_points, 10_000);
    let late = learner.late.as_ref().unwrap();
    assert_eq!(late.submission_id, "late");
    assert_eq!(late.received_at, deadline + 1);
    assert_eq!(late.result, RunResult::WrongAnswer);
    assert_eq!(late.score_basis_points, 0);
    for (principal, submitted, pending, system_error) in [
        (&absent, false, false, false),
        (&pending, true, true, false),
        (&failed, true, false, true),
    ] {
        let row = row(principal);
        assert_eq!(row.has_submission, submitted);
        assert_eq!(row.has_pending, pending);
        assert_eq!(row.has_system_error, system_error);
        assert!(row.on_time.is_none() && row.late.is_none());
    }
}
