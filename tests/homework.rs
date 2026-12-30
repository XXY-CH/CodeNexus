use codenexus_core::{
    ide::{submit, AuthorizedProblem, JobReceipt, Language},
    identity::{hash_password, login, AccountRecord},
    judging::SubmissionContext,
    progression::Difficulty,
    roster::{ClassLabel, ClassRoster, Grade, RosterScope},
    runtime::{
        store::{
            AssignmentDefinition, AssignmentPublishError, AssignmentReceipt, HomeworkDefinition,
            HomeworkProblem, PublicProblem, Store,
        },
        RunResult, TestCase,
    },
};
use codenexus_teaching::TeachingStore;
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn homework_publication_receipts_and_roster_snapshots() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store.init().unwrap();
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let password = "homework test password";
    let hash = hash_password(password).unwrap();
    let mut account = |id, role| {
        db.execute(
            "INSERT INTO public.codenexus_v2_accounts (id, role, password_hash) VALUES ($1,$2,$3)",
            &[&id, &role, &hash],
        )
        .unwrap();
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
    let owner = account("owner", "teacher");
    let peer = account("peer", "teacher");
    let learner = account("learner", "student");
    let absent = account("absent", "student");
    let outsider = account("outsider", "student");
    let scope = RosterScope {
        school_id: "school".into(),
        academic_year: 2026,
        grade: Grade::G10,
    };
    let label = ClassLabel::Numeric(10);
    store
        .set_school_admins(&scope.school_id, &[owner.id().into()])
        .unwrap();
    let snapshot = teaching
        .initialize_roster(
            &owner,
            &scope,
            vec![ClassRoster {
                label,
                students: vec![learner.id().into(), absent.id().into()],
                teachers: vec![owner.id().into(), peer.id().into()],
            }],
        )
        .unwrap();
    let class = snapshot.class_id(label).unwrap();
    for id in ["a", "b"] {
        store
            .publish(
                id,
                "r1",
                &[TestCase {
                    input: "".into(),
                    expected: "OK".into(),
                }],
            )
            .unwrap();
        store
            .publish_public_problem(PublicProblem {
                problem_id: id,
                revision: "r1",
                title: id,
                statement: "Print OK",
                difficulty: Difficulty::Basic,
                tags: &[],
                samples: &[],
            })
            .unwrap();
    }
    let assignment = AssignmentDefinition {
        assignment_id: "legacy",
        problem_id: "a",
        revision: "r1",
        deadline: 0,
    };
    teaching
        .publish_roster_assignment(&owner, &scope, label, assignment)
        .unwrap();

    let problem = |id: &str| HomeworkProblem {
        problem_id: id.into(),
        revision: "r1".into(),
    };
    let mut definition = HomeworkDefinition {
        title: "Two questions".into(),
        deadline: i64::MAX,
        allow_late: false,
        problems: vec![problem("b"), problem("missing")],
        target_tiers: None,
    };
    let draft = teaching
        .save_homework_draft(&owner, &class, "work", &definition)
        .unwrap();
    assert!(!draft.published);
    assert!(draft.questions.is_empty());
    for actor in [&peer, &learner, &outsider] {
        assert!(store.homework(actor, &class, "work").unwrap().is_none());
        assert!(store.my_homework(actor, &class).unwrap().is_empty());
    }
    assert!(teaching
        .save_homework_draft(&owner, "fake", "work", &definition)
        .is_err());
    let error = teaching
        .publish_homework(&owner, &class, "work")
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<AssignmentPublishError>(),
        Some(AssignmentPublishError::ProblemNotFound)
    ));
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM public.codenexus_v2_assignments WHERE homework_id IS NOT NULL",
            &[],
        )
        .unwrap()
        .get::<_, i64>(0),
        0
    );
    assert_eq!(store.homework(&owner, &class, "work").unwrap(), Some(draft));

    definition.problems[1] = problem("a");
    teaching
        .save_homework_draft(&owner, &class, "work", &definition)
        .unwrap();
    let published = teaching.publish_homework(&owner, &class, "work").unwrap();
    assert!(published.published);
    assert_eq!(
        published,
        teaching.publish_homework(&owner, &class, "work").unwrap()
    );
    assert_eq!(
        store.homework(&peer, &class, "work").unwrap(),
        Some(published.clone())
    );
    assert!(store.homework(&outsider, &class, "work").unwrap().is_none());
    assert!(teaching
        .save_homework_draft(&owner, &class, "work", &definition)
        .is_err());
    assert_eq!(published.questions[0].position, 1);
    assert_eq!(published.questions[1].position, 2);
    let first = &published.questions[0].assignment_id;
    let second = &published.questions[1].assignment_id;
    assert_ne!(first, second);
    assert_eq!(
        store
            .assignment_detail(&learner, &class, first)
            .unwrap()
            .unwrap()
            .problem_id,
        "b"
    );
    assert_eq!(
        store
            .my_assignments(&learner, &class, None, 100)
            .unwrap()
            .assignments[0]
            .assignment_id,
        "legacy"
    );
    let python = Language::Python3;
    let code = "print('OK')";
    let receipt = store
        .submit_assignment(&learner, &class, first, "req", python, code)
        .unwrap();
    assert!(matches!(receipt, AssignmentReceipt::Queued(_)));
    let claim = store.claim(120).unwrap().unwrap();
    assert!(store.finish(&claim, RunResult::Accepted).unwrap());
    assert_eq!(
        store
            .submit_assignment(&outsider, &class, first, "req", python, code)
            .unwrap(),
        AssignmentReceipt::NotFound
    );
    let grades = store
        .my_homework_grades(&learner, &class, "work")
        .unwrap()
        .unwrap();
    assert_eq!(
        grades[0].on_time.as_ref().unwrap().score_basis_points,
        10000
    );
    assert!(!grades[1].has_submission);
    let reports = teaching
        .homework_report(&peer, &class, "work")
        .unwrap()
        .unwrap();
    assert_eq!(
        reports
            .iter()
            .map(|question| question.problem_id.as_str())
            .collect::<Vec<_>>(),
        ["b", "a"]
    );
    assert_eq!(reports[0].learners.len(), 2);
    assert_eq!(reports[0].learners[0].learner_id, absent.id());
    assert!(!reports[0].learners[0].has_submission);

    // Simulate time passing while keeping the original receipt.
    db.execute("UPDATE public.codenexus_v2_assignments SET deadline = 0 WHERE class_id = $1 AND homework_id = 'work'", &[&class]).unwrap();
    assert_eq!(
        store
            .submit_assignment(&learner, &class, first, "req", python, code)
            .unwrap(),
        receipt
    );
    assert_eq!(
        store
            .submit_assignment(&learner, &class, first, "req", python, "changed")
            .unwrap(),
        AssignmentReceipt::Conflict
    );
    assert_eq!(
        store
            .submit_assignment(&learner, &class, second, "req", python, code)
            .unwrap(),
        AssignmentReceipt::DeadlinePassed
    );

    let formal = submit(
        &learner,
        &AuthorizedProblem::new(
            "a".into(),
            "r1".into(),
            SubmissionContext::ClassAssignment {
                class_id: class.clone(),
                assignment_id: second.clone(),
            },
            [python],
            [],
        )
        .unwrap(),
        JobReceipt::new("caller-chosen".into(), 0).unwrap(),
        python,
        code.into(),
    )
    .unwrap();
    assert!(store.enqueue_assignment(&learner, &formal).is_err());
    definition.allow_late = true;
    definition.deadline = 0;
    teaching
        .save_homework_draft(&owner, &class, "late", &definition)
        .unwrap();
    let late = teaching.publish_homework(&owner, &class, "late").unwrap();
    for id in ["legacy", late.questions[0].assignment_id.as_str()] {
        assert!(matches!(
            store
                .submit_assignment(&learner, &class, id, "req", python, code)
                .unwrap(),
            AssignmentReceipt::Queued(_)
        ));
    }
    let later_label = ClassLabel::Elective(1);
    let later = teaching
        .regroup_roster(
            &owner,
            &scope,
            vec![ClassRoster {
                label: later_label,
                students: vec![learner.id().into(), absent.id().into()],
                teachers: vec![owner.id().into()],
            }],
        )
        .unwrap();
    assert!(store
        .homework(&learner, &later.class_id(later_label).unwrap(), "work")
        .unwrap()
        .is_none());
    assert!(teaching
        .homework_report(&peer, &class, "work")
        .unwrap()
        .is_some());
    assert_eq!(store.my_homework(&learner, &class).unwrap().len(), 2);
}
