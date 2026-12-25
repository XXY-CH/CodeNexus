use codenexus_core::identity::{hash_password, login, AccountRecord, Role};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::progression::Difficulty;
use codenexus_core::runtime::store::{catalog::ProblemPublication, PublicProblem};
use codenexus_core::runtime::store::{ContestDefinition, ContestOptions, ContestProblem, Store};
use codenexus_core::runtime::TestCase;
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn contest_discovery_registration_and_spectators() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let now: i64 = db
        .query_one(
            "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
            &[],
        )
        .unwrap()
        .get(0);
    let password = "contest directory test password";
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
    let student = principal("entrant", "student");
    let spectator = principal("viewer", "student");
    let teacher = principal("visitor", "teacher");

    let problems = [ContestProblem {
        problem_id: "private-problem",
        revision: "first",
    }];
    store
        .create_account("host", Role::Teacher, password)
        .unwrap();
    let scope = SubmissionContext::Contest {
        contest_id: "a".into(),
    };
    store
        .save_problem_draft(
            &organizer,
            PublicProblem {
                problem_id: "private-problem",
                revision: "first",
                title: "Private statement",
                statement: "Compute the sum",
                difficulty: Difficulty::Basic,
                tags: &[],
                samples: &[],
            },
            &[TestCase {
                input: "private".into(),
                expected: "hidden".into(),
            }],
        )
        .unwrap();
    store
        .publish_problem_draft(
            &organizer,
            "private-problem",
            "first",
            ProblemPublication::Scoped,
        )
        .unwrap();
    assert!(store.public_problem("private-problem").unwrap().is_none());
    let definition = |contest_id| ContestDefinition {
        contest_id,
        starts_at: now + 120,
        ends_at: now + 7200,
        freeze_at: Some(now + 3600),
        problems: &problems,
    };
    let options = ContestOptions {
        title: Some("School ACM"),
        format: Default::default(),
        registration_opens_at: now - 600,
        registration_closes_at: Some(now + 60),
        spectator_scoreboard: true,
        ..Default::default()
    };
    assert!(store
        .publish_contest_with_options(
            &organizer,
            definition("a"),
            ContestOptions {
                registration_closes_at: Some(now - 601),
                ..options
            }
        )
        .is_err());
    store
        .publish_contest_with_options(&organizer, definition("a"), options)
        .unwrap();
    store
        .publish_contest_with_options(&organizer, definition("a"), options)
        .unwrap();
    assert!(store
        .publish_contest_with_options(
            &organizer,
            definition("a"),
            ContestOptions {
                spectator_scoreboard: false,
                ..options
            }
        )
        .is_err());
    store
        .publish_contest_with_options(
            &organizer,
            definition("b"),
            ContestOptions {
                registration_opens_at: now + 60,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(store
        .publish_contest_with_options(&teacher, definition("stolen"), options)
        .is_err());
    assert!(store.contest_info(&teacher, "stolen").unwrap().is_none());
    assert!(store
        .scoped_problem(&organizer, &scope, "private-problem")
        .unwrap()
        .is_some());
    assert!(store
        .scoped_problem(&student, &scope, "private-problem")
        .unwrap()
        .is_none());
    let first = store.contests(&student, None, 1).unwrap();
    assert_eq!(first.contests[0].title, "School ACM");
    assert!(first.contests[0].registration_open);
    assert!(!first.contests[0].registered);
    assert_eq!(
        first.contests[0]
            .rules
            .penalty_minutes_per_wrong_before_first_ac,
        20
    );
    let next = store.contests(&student, first.next.as_deref(), 1).unwrap();
    assert_eq!(next.contests[0].contest_id, "b");
    assert!(!next.contests[0].registration_open);
    let last = store.contests(&student, Some("z"), 1).unwrap();
    assert!(last.contests.is_empty() && last.next.is_none());
    assert!(store.register_contest(&student, "b").is_err());
    assert!(store.register_contest(&teacher, "a").is_err());
    store.register_contest(&student, "a").unwrap();
    assert!(
        store
            .contest_info(&student, "a")
            .unwrap()
            .unwrap()
            .registered
    );
    assert!(
        store
            .contest_info(&organizer, "a")
            .unwrap()
            .unwrap()
            .organizer
    );
    assert!(store.contest_info(&student, "missing").unwrap().is_none());
    assert_eq!(
        store.contest_problems(&organizer, "a").unwrap()[0].revision,
        "first"
    );
    assert!(store.contest_problems(&student, "a").unwrap().is_empty());
    assert!(store
        .scoped_problem(&student, &scope, "private-problem")
        .unwrap()
        .is_none());
    assert!(store.contest_scoreboard(&spectator, "b").unwrap().is_none());

    // Move the fixture across the phase boundaries using the PostgreSQL clock.
    db.execute("UPDATE public.codenexus_v2_contests SET starts_at=$1,freeze_at=$2,registration_closes_at=$3 WHERE contest_id='a'", &[&(now-60),&(now-1),&(now-61)]).unwrap();
    assert!(
        !store
            .contest_info(&student, "a")
            .unwrap()
            .unwrap()
            .registration_open
    );
    assert!(store.register_contest(&spectator, "a").is_err());
    store.register_contest(&student, "a").unwrap(); // retry acknowledges the original membership
    assert_eq!(
        store.contest_problems(&student, "a").unwrap()[0].problem_id,
        "private-problem"
    );
    assert!(store.contest_problems(&spectator, "a").unwrap().is_empty());
    assert!(store.contest_problems(&teacher, "a").unwrap().is_empty());
    let pinned = store
        .scoped_problem(&student, &scope, "private-problem")
        .unwrap()
        .unwrap();
    assert_eq!(pinned.statement, "Compute the sum");
    assert_eq!(pinned.entry.revision, "first");
    assert!(!serde_json::to_string(&pinned).unwrap().contains("hidden"));
    for viewer in [&spectator, &teacher] {
        assert!(store
            .scoped_problem(viewer, &scope, "private-problem")
            .unwrap()
            .is_none());
    }
    let viewers = [&teacher, &student, &organizer, &spectator];
    let boards = store.contest_scoreboard_batch("a", &viewers).unwrap();
    for (i, viewer) in viewers.iter().enumerate() {
        let board = store.contest_scoreboard(viewer, "a").unwrap().unwrap();
        assert_eq!(board.frozen, i != 2);
        assert_eq!(Some(&board), boards[i].as_deref());
    }
    db.execute(
        "UPDATE public.codenexus_v2_contests SET ends_at=$1 WHERE contest_id='a'",
        &[&now],
    )
    .unwrap();
    store.unfreeze_contest(&organizer, "a").unwrap();
    assert!(
        !store
            .contest_scoreboard(&teacher, "a")
            .unwrap()
            .unwrap()
            .frozen
    );
    assert_eq!(store.contest_problems(&student, "a").unwrap().len(), 1);
    assert!(store.contest_problems(&spectator, "a").unwrap().is_empty());
}

#[path = "contest_directory/ioi.rs"]
mod ioi;
