use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Barrier};
use std::thread;

use codenexus_core::identity::{login, AccountRecord};
use codenexus_core::roster::{ClassLabel, ClassRoster, Grade, RosterScope};
use codenexus_core::runtime::store::Store;
use codenexus_teaching::TeachingStore;
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn school_grants_and_rosters_survive_reconnection_and_concurrent_publication() {
    let url =
        std::env::var("CODENEXUS_TEST_DATABASE_URL").expect("set CODENEXUS_TEST_DATABASE_URL");
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut teaching = TeachingStore::connect(&url).unwrap();

    let hash = codenexus_core::identity::hash_password("fixture password").unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    for (id, role) in [
        ("admin-a", "teacher"),
        ("admin-b", "teacher"),
        ("teacher-a", "teacher"),
        ("student-a", "student"),
    ] {
        db.execute(
            "INSERT INTO public.codenexus_v2_accounts (id, role, enabled, password_hash)
             VALUES ($1, $2, TRUE, $3)",
            &[&id, &role, &hash],
        )
        .unwrap();
    }
    let principal = |id, role| {
        login(
            &AccountRecord {
                id,
                role,
                enabled: true,
                password_hash: &hash,
            },
            "fixture password",
        )
        .unwrap()
    };
    let admin = principal("admin-a", "teacher");
    let other_admin = principal("admin-b", "teacher");
    let student = principal("student-a", "student");

    let first = RosterScope {
        school_id: "school-a".into(),
        academic_year: 2026,
        grade: Grade::G10,
    };
    let second = RosterScope {
        academic_year: 2027,
        grade: Grade::G11,
        ..first.clone()
    };
    let third = RosterScope {
        academic_year: 2028,
        grade: Grade::G12,
        ..first.clone()
    };
    let other_school = RosterScope {
        school_id: "school-b".into(),
        ..first.clone()
    };

    store
        .set_school_admins("school-a", &["admin-a".into()])
        .unwrap();
    store
        .set_school_admins("school-b", &["admin-b".into()])
        .unwrap();
    assert!(store
        .set_school_admins("school-a", &["student-a".into()])
        .is_err());
    let class = |label, teacher: &str| ClassRoster {
        label,
        students: vec!["student-a".into()],
        teachers: vec![teacher.into()],
    };
    assert!(teaching
        .initialize_roster(&student, &first, vec![])
        .is_err());
    assert!(teaching
        .initialize_roster(&admin, &other_school, vec![])
        .is_err());
    assert!(teaching
        .initialize_roster(
            &admin,
            &first,
            vec![class(ClassLabel::Numeric(1), "student-a")]
        )
        .is_err());
    assert!(teaching
        .initialize_roster(
            &admin,
            &first,
            vec![class(ClassLabel::Numeric(1), "unknown")]
        )
        .is_err());
    assert!(teaching.roster_snapshot(&admin, &first).unwrap().is_none());

    let start = Arc::new(Barrier::new(2));
    let results = thread::scope(|threads| {
        let spawn = |number| {
            let start = Arc::clone(&start);
            let (url, admin, first) = (&url, &admin, &first);
            threads.spawn(move || {
                let mut writer = TeachingStore::connect(url).unwrap();
                start.wait();
                writer.initialize_roster(
                    admin,
                    first,
                    vec![class(ClassLabel::Numeric(number), "teacher-a")],
                )
            })
        };
        let left = spawn(1);
        let right = spawn(2);
        [left.join().unwrap(), right.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let initial = results.into_iter().find_map(Result::ok).unwrap();
    let first_label = initial.student_class("student-a").unwrap();
    let mut publisher = Store::connect(&url).unwrap();
    let mut teaching_pub = TeachingStore::connect(&url).unwrap();
    publisher
        .publish(
            "published-problem",
            "v1",
            &[codenexus_core::runtime::TestCase {
                input: "".into(),
                expected: "7".into(),
            }],
        )
        .unwrap();
    let assignment = || codenexus_core::runtime::store::AssignmentDefinition {
        assignment_id: "week1",
        problem_id: "published-problem",
        revision: "v1",
        deadline: 100,
    };
    let teacher = principal("teacher-a", "teacher");
    publisher
        .set_legacy_problem_grant("published-problem", "v1", teacher.id(), true)
        .unwrap();
    assert!(teaching_pub
        .publish_roster_assignment(&other_admin, &first, first_label, assignment())
        .is_err());
    let published = teaching_pub
        .publish_roster_assignment(&teacher, &first, first_label, assignment())
        .unwrap();
    let report = teaching_pub
        .assignment_report(&teacher, &published, "week1")
        .unwrap()
        .unwrap();
    assert_eq!(report.learners[0].learner_id, student.id());
    assert_eq!(
        teaching
            .initialize_roster(&admin, &first, vec![class(first_label, "teacher-a")])
            .unwrap(),
        initial
    );
    assert!(teaching.regroup_roster(&admin, &first, vec![]).is_err());
    assert!(teaching
        .initialize_roster(
            &admin,
            &second,
            vec![class(ClassLabel::Elective(4), "admin-a")]
        )
        .is_err());
    let regrouped = teaching
        .regroup_roster(
            &admin,
            &first,
            vec![class(ClassLabel::Elective(4), "admin-a")],
        )
        .unwrap();
    let teachers = BTreeMap::from([(ClassLabel::Elective(4), BTreeSet::new())]);
    let promoted = teaching
        .promote_roster(&admin, &second, teachers.clone())
        .unwrap();

    drop(store);
    drop(teaching);
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut teaching = TeachingStore::connect(&url).unwrap();
    assert_eq!(
        teaching.roster_snapshot(&admin, &first).unwrap(),
        Some(initial)
    );
    assert_eq!(
        teaching.roster_snapshot(&admin, &second).unwrap(),
        Some(regrouped)
    );
    assert_eq!(
        teaching.roster_snapshot(&admin, &third).unwrap(),
        Some(promoted.clone())
    );
    assert_eq!(
        teaching.promote_roster(&admin, &second, teachers).unwrap(),
        promoted
    );
    assert!(teaching.roster_snapshot(&other_admin, &first).is_err());
    assert!(teaching
        .roster_snapshot(&other_admin, &other_school)
        .unwrap()
        .is_none());

    db.execute(
        "UPDATE public.codenexus_v2_accounts SET enabled = FALSE WHERE id = 'teacher-a'",
        &[],
    )
    .unwrap();
    assert!(teaching
        .roster_snapshot(&admin, &first)
        .unwrap()
        .unwrap()
        .teacher_classes("teacher-a")
        .next()
        .is_some());
    store.set_school_admins("school-a", &[]).unwrap();
    assert!(teaching.roster_snapshot(&admin, &first).is_err());
    assert!(teaching.initialize_roster(&admin, &first, vec![]).is_err());
    assert!(store
        .school_admins("school-b")
        .unwrap()
        .can_administer(&other_admin, "school-b"));
}
