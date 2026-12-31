use codenexus_core::classroom::{analyze, InsightResult};
use codenexus_core::ide::{submit, AuthorizedProblem, JobReceipt, Language};
use codenexus_core::identity::{hash_password, login, AccountRecord, Principal};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::roster::{ClassLabel, ClassRoster, Grade, RosterScope};
use codenexus_core::runtime::store::{AssignmentDefinition, Store};
use codenexus_core::runtime::{RunResult, TestCase};
use codenexus_teaching::TeachingStore;
use postgres::{Client, NoTls};

struct CapturedInput(std::cell::RefCell<Option<serde_json::Value>>);

impl codenexus_core::classroom::InsightProvider for CapturedInput {
    fn insights(
        &self,
        input: &codenexus_core::classroom::InsightInput,
    ) -> Result<Vec<codenexus_core::classroom::Insight>, codenexus_core::classroom::ProviderError>
    {
        self.0.replace(Some(serde_json::to_value(input).unwrap()));
        Ok(vec![codenexus_core::classroom::Insight {
            observation: "One learner passed".into(),
            teaching_action: "Review the next problem".into(),
            evidence_ids: vec![input.tags[0].evidence_id().into()],
        }])
    }
}

fn class(label: ClassLabel, students: &[&str], teacher: &str) -> ClassRoster {
    ClassRoster {
        label,
        students: students.iter().map(|id| (*id).into()).collect(),
        teachers: vec![teacher.into()],
    }
}

fn publish(
    teaching: &mut TeachingStore,
    teacher: &Principal,
    scope: &RosterScope,
    label: ClassLabel,
    id: &str,
) -> String {
    teaching
        .publish_roster_assignment(
            teacher,
            scope,
            label,
            AssignmentDefinition {
                assignment_id: id,
                problem_id: "math",
                revision: "first",
                deadline: 100,
            },
        )
        .unwrap()
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn classroom_reads_follow_assignment_snapshots_across_schools_and_years() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let hash = hash_password("sample classroom pass").unwrap();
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
            "sample classroom pass",
        )
        .unwrap()
    };
    let admin = account("admin", "teacher");
    let original = account("original", "teacher");
    let elective = account("elective", "teacher");
    let foreign = account("foreign", "teacher");
    let learner = account("learner", "student");
    let absent = account("=absent,\"csv\"", "student");
    let outsider = account("outside", "student");
    let unaffiliated = account("independent", "student");
    let first = RosterScope {
        school_id: "校:1".into(),
        academic_year: 2026,
        grade: Grade::G10,
    };
    let other = RosterScope {
        school_id: "校:2".into(),
        ..first.clone()
    };
    let next = RosterScope {
        academic_year: 2027,
        grade: Grade::G11,
        ..first.clone()
    };
    let numeric = ClassLabel::Numeric(10);
    let label_a = ClassLabel::Elective(1);
    let label_b = ClassLabel::Academic(1);
    for scope in [&first, &other] {
        store
            .set_school_admins(&scope.school_id, &[admin.id().into()])
            .unwrap();
    }
    teaching
        .initialize_roster(
            &admin,
            &first,
            vec![class(numeric, &[learner.id(), absent.id()], original.id())],
        )
        .unwrap();
    teaching
        .initialize_roster(
            &admin,
            &other,
            vec![class(numeric, &[outsider.id()], foreign.id())],
        )
        .unwrap();
    store
        .publish(
            "math",
            "first",
            &[TestCase {
                input: "".into(),
                expected: "OK".into(),
            }],
        )
        .unwrap();
    store
        .publish_public_problem(codenexus_core::runtime::store::PublicProblem {
            problem_id: "math",
            revision: "first",
            title: "Math",
            statement: "Print OK",
            difficulty: codenexus_core::progression::Difficulty::Basic,
            tags: &["mathematics", "private lesson label"],
            samples: &[],
        })
        .unwrap();
    let old_class = publish(&mut teaching, &original, &first, numeric, "work");
    publish(&mut teaching, &original, &first, numeric, "extra");
    let foreign_class = publish(&mut teaching, &foreign, &other, numeric, "work");
    teaching
        .regroup_roster(
            &admin,
            &first,
            vec![
                class(label_a, &[learner.id()], elective.id()),
                class(label_b, &[absent.id()], original.id()),
            ],
        )
        .unwrap();
    let new_class = publish(&mut teaching, &elective, &next, label_a, "work");

    let classes = store.my_classes(&learner, None).unwrap();
    assert_eq!(
        classes
            .iter()
            .map(|c| (&c.class_id, c.label.as_str(), c.grade))
            .collect::<Vec<_>>(),
        vec![(&new_class, "A1", 11), (&old_class, "10", 10)]
    );
    assert_eq!(classes[0].teachers, [elective.id()]);
    assert_eq!(classes[1].school_id, first.school_id);
    assert_eq!(
        store.my_classes(&original, Some(2027)).unwrap()[0].label,
        "B1"
    );
    assert_eq!(
        store.my_classes(&outsider, None).unwrap()[0].class_id,
        foreign_class
    );
    assert!(store.my_classes(&unaffiliated, None).unwrap().is_empty());
    assert!(store.my_classes(&admin, None).unwrap().is_empty());

    let page = store.my_assignments(&learner, &old_class, None, 1).unwrap();
    assert_eq!(page.next.as_deref(), Some("extra"));
    let page = store
        .my_assignments(&learner, &old_class, page.next.as_deref(), 1)
        .unwrap();
    assert_eq!(page.next, None);
    let detail = store
        .assignment_detail(&original, &old_class, "work")
        .unwrap()
        .unwrap();
    assert_eq!(page.assignments, [detail]);
    assert!(store.my_assignments(&learner, &old_class, None, 0).is_err());
    for actor in [&outsider, &elective, &admin, &foreign] {
        assert!(store
            .assignment_detail(actor, &old_class, "work")
            .unwrap()
            .is_none());
        assert!(store
            .my_assignments(actor, &old_class, None, 5)
            .unwrap()
            .assignments
            .is_empty());
        assert!(store
            .my_assignment_grade(actor, &old_class, "work")
            .unwrap()
            .is_none());
    }
    let problem = AuthorizedProblem::new(
        "math".into(),
        "first".into(),
        SubmissionContext::ClassAssignment {
            class_id: old_class.clone(),
            assignment_id: "work".into(),
        },
        [Language::Python3],
        [],
    )
    .unwrap();
    for (id, at, outcome) in [
        ("boundary", 100, RunResult::WrongAnswer),
        ("late", 101, RunResult::Accepted),
    ] {
        let job = submit(
            &learner,
            &problem,
            JobReceipt::new(id.into(), at).unwrap(),
            Language::Python3,
            "print('OK')".into(),
        )
        .unwrap();
        store.enqueue_assignment(&learner, &job).unwrap();
        let claim = store.claim(30).unwrap().unwrap();
        assert!(store.finish(&claim, outcome).unwrap());
    }
    let grade = store
        .my_assignment_grade(&learner, &old_class, "work")
        .unwrap()
        .unwrap();
    assert_eq!(grade.on_time.as_ref().unwrap().score_basis_points, 0);
    assert_eq!(grade.late.as_ref().unwrap().score_basis_points, 10_000);
    let class_report = teaching
        .assignment_report(&original, &old_class, "work")
        .unwrap()
        .unwrap();
    assert!(class_report.learners.contains(&grade));
    let absent_grade = store
        .my_assignment_grade(&absent, &old_class, "work")
        .unwrap()
        .unwrap();
    assert!(!absent_grade.has_submission);
    assert!(class_report.learners.contains(&absent_grade));
    assert!(teaching
        .assignment_report(&learner, &old_class, "work")
        .unwrap()
        .is_none());

    let page = store
        .assignment_submission_history(&original, &old_class, "work", learner.id(), None, 1)
        .unwrap()
        .unwrap();
    assert_eq!(page.entries[0].submission_id, "late");
    let last = store
        .assignment_submission_history(
            &learner,
            &old_class,
            "work",
            learner.id(),
            page.next.as_ref(),
            5,
        )
        .unwrap()
        .unwrap();
    assert_eq!(last.entries.len(), 1);
    assert_eq!(last.entries[0].submission_id, "boundary");
    assert!(last.next.is_none());
    for (actor, target) in [
        (&learner, absent.id()),
        (&elective, learner.id()),
        (&admin, learner.id()),
        (&original, outsider.id()),
    ] {
        assert!(store
            .assignment_submission_history(actor, &old_class, "work", target, None, 5)
            .unwrap()
            .is_none());
    }
    assert!(store
        .assignment_submission_history(&original, &old_class, "extra", learner.id(), None, 5)
        .unwrap()
        .unwrap()
        .entries
        .is_empty());
    let source = store
        .assignment_submission_source(&original, &old_class, "work", "late")
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            source.learner_id.as_str(),
            source.language.as_str(),
            source.source.as_str()
        ),
        (learner.id(), "python3", "print('OK')")
    );
    for (actor, class_id, id) in [
        (&learner, &old_class, "work"),
        (&admin, &old_class, "work"),
        (&elective, &old_class, "work"),
        (&foreign, &foreign_class, "work"),
        (&elective, &new_class, "work"),
        (&original, &old_class, "extra"),
    ] {
        assert!(store
            .assignment_submission_source(actor, class_id, id, "late")
            .unwrap()
            .is_none());
    }
    let export = teaching
        .export_assignment_grades_csv(&original, &old_class, Some("work"))
        .unwrap()
        .unwrap();
    assert_eq!(export.lines().count(), 3);
    assert!(export.contains("\"learner\",true,false,false,0,10000\r\n"));
    assert!(export.contains("\"'=absent,\"\"csv\"\"\",false,false,false,,\r\n"));
    let all = teaching
        .export_assignment_grades_csv(&original, &old_class, None)
        .unwrap()
        .unwrap();
    assert_eq!(all.lines().count(), 5);
    assert!(all.contains("\"extra\""));
    let provider = CapturedInput(Default::default());
    for denied in [&learner, &elective, &admin, &foreign] {
        assert!(teaching
            .export_assignment_grades_csv(denied, &old_class, None)
            .unwrap()
            .is_none());
        assert!(teaching
            .assignment_analysis(denied, &old_class, "work", Some(&provider))
            .unwrap()
            .is_none());
        assert!(store
            .assignment_aggregate(denied, &old_class, "work")
            .unwrap()
            .is_none());
    }
    assert!(provider.0.borrow().is_none());
    let extra = teaching
        .assignment_analysis(&original, &old_class, "extra", None)
        .unwrap()
        .unwrap();
    assert_eq!(extra.aggregate.counts.problem_count, 1);
    assert_eq!(extra.aggregate.counts.attempt_count, 0);
    assert_eq!(extra.aggregate.enrollment.unwrap().unsubmitted, 2);
    // Teaching projects activity only. The gateway reads the revision's tags
    // from Core and filters the aggregate before invoking an insight provider.
    assert!(extra.aggregate.tags.is_empty());
    let core_extra = store
        .assignment_aggregate(&original, &old_class, "extra")
        .unwrap()
        .unwrap();
    assert_eq!(core_extra.counts, extra.aggregate.counts);
    assert_eq!(core_extra.enrollment, extra.aggregate.enrollment);
    assert_eq!(core_extra.tags.len(), 2);
    assert!(core_extra
        .tags
        .iter()
        .all(|row| row.counts.attempt_count == 0));
    // Pending and system-error submissions count as participation only.
    for id in ["sys-error", "queued"] {
        let job = submit(
            &absent,
            &problem,
            JobReceipt::new(id.into(), 105).unwrap(),
            Language::Python3,
            "print('OK')".into(),
        )
        .unwrap();
        store.enqueue_assignment(&absent, &job).unwrap();
        if id == "sys-error" {
            let claim = store.claim(30).unwrap().unwrap();
            assert!(store.finish(&claim, RunResult::SystemError).unwrap());
        }
    }
    let activity = teaching
        .assignment_analysis(&original, &old_class, "work", Some(&provider))
        .unwrap()
        .unwrap();
    assert!(matches!(activity.model, InsightResult::NoEvidence));
    assert!(provider.0.borrow().is_none());
    let report = store
        .assignment_aggregate(&original, &old_class, "work")
        .unwrap()
        .unwrap();
    assert_eq!(activity.aggregate.counts, report.counts);
    assert_eq!(activity.aggregate.enrollment, report.enrollment);
    let analysis = analyze(report, Some(&provider));
    assert!(matches!(analysis.model, InsightResult::Available { .. }));
    let payload = provider.0.into_inner().unwrap();
    assert_eq!(
        payload["enrollment"],
        serde_json::json!({"enrolled":2,"submitted":2,"unsubmitted":0})
    );
    assert_eq!(payload["attempt_count"], 2);
    assert_eq!(payload["learner_count"], 1);
    assert_eq!(payload["passed_learner_problem_count"], 1);
    assert_eq!(payload["tags"].as_array().unwrap().len(), 1);
    assert_eq!(payload["tags"][0]["tag"], "mathematics");
    assert!(!payload.to_string().contains("private lesson label"));
    assert!(!payload.to_string().contains("=absent"));
}
