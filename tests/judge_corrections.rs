use codenexus_core::{
    ide::{submit, AuthorizedProblem, JobReceipt, Language},
    identity::{Principal, Role},
    judging::SubmissionContext,
    progression::Difficulty,
    runtime::{
        store::{
            catalog::ProblemPublication, CorrectionContext, CorrectionOutcome, CorrectionRequest,
            OperationScope, PracticeReceipt, PublicProblem, Store,
        },
        RunResult, TestCase,
    },
};
use postgres::{Client, NoTls};

fn account(store: &mut Store, id: &str, role: Role) -> Principal {
    store.create_account(id, role, "fixture password").unwrap();
    store
        .open_session(id, "fixture password")
        .unwrap()
        .principal
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn correction_requeues_only_matching_receipts_and_routes_new_ones() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store.set_cpp_enabled(true).unwrap();
    let author = account(&mut store, "author", Role::Teacher);
    let admin = account(&mut store, "admin", Role::Teacher);
    let student = account(&mut store, "student", Role::Student);
    store.set_site_operator(author.id(), true).unwrap();
    store
        .set_school_admins("a", &[admin.id().to_owned()])
        .unwrap();
    let site = OperationScope::Site;
    let school = OperationScope::School("a");

    let publish = |store: &mut Store, revision: &str, visibility| {
        store
            .save_problem_draft(
                &author,
                PublicProblem {
                    problem_id: "p",
                    revision,
                    title: "P",
                    statement: "P",
                    difficulty: Difficulty::Basic,
                    tags: &[],
                    samples: &[],
                },
                &[TestCase {
                    input: revision.into(),
                    expected: revision.into(),
                }],
            )
            .unwrap();
        store
            .publish_problem_draft(&author, "p", revision, visibility)
            .unwrap();
    };
    publish(&mut store, "r1", ProblemPublication::PublicNow);
    publish(&mut store, "private", ProblemPublication::Scoped);
    let practice = |store: &mut Store, revision, key| match store
        .submit_public_practice(&student, "p", revision, key, Language::Python3, "pass")
        .unwrap()
    {
        PracticeReceipt::Queued(id) => id,
        _ => panic!("expected a practice receipt"),
    };
    let first = practice(&mut store, "r1", "first");
    let old = store.claim(60).unwrap().unwrap();
    assert_eq!(store.claim_case(&old, 0).unwrap().input, "r1");

    let mut db = Client::connect(&url, NoTls).unwrap();
    for revision in ["original", "corrected"] {
        store
            .publish(
                "legacy",
                revision,
                &[TestCase {
                    input: revision.into(),
                    expected: revision.into(),
                }],
            )
            .unwrap();
    }
    db.execute(
        "INSERT INTO public.codenexus_v2_assignments
            (class_id,assignment_id,problem_id,revision,deadline,students,teachers)
         VALUES ('roster:1:a:2026:10:1','legacy','legacy','original',100,ARRAY['student'],ARRAY['admin'])",
        &[],
    )
    .unwrap();
    let legacy = CorrectionRequest {
        context: CorrectionContext::Assignment {
            class_id: "roster:1:a:2026:10:1",
            assignment_id: "legacy",
        },
        problem_id: "legacy",
        original_revision: "original",
        expected_judge_revision: "original",
        judge_revision: "corrected",
        key: "legacy",
    };
    assert_eq!(
        store
            .rejudge_with_correction(&admin, school, legacy)
            .unwrap(),
        CorrectionOutcome::NotFound
    );
    store
        .set_legacy_problem_grant("legacy", "corrected", admin.id(), true)
        .unwrap();
    assert_eq!(
        store
            .rejudge_with_correction(&admin, school, legacy)
            .unwrap(),
        CorrectionOutcome::Requeued { submissions: 0 }
    );
    db.batch_execute(r#"
        INSERT INTO public.codenexus_v2_assignments(class_id,assignment_id,problem_id,revision,deadline,students,teachers)
            VALUES ('roster:1:a:2026:10:1','assignment','p','r1',100,ARRAY['student'],ARRAY['admin']);
        INSERT INTO public.codenexus_v2_contests(contest_id,organizer_id,starts_at,ends_at)
            VALUES ('cup','author',1,100);
        INSERT INTO public.codenexus_v2_contest_problems(contest_id,problem_id,revision) VALUES ('cup','p','r1');
        INSERT INTO public.codenexus_v2_contest_registrations VALUES ('cup','student');
        INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,contest_id,contest_official,contest_received_at_us,language)
            VALUES ('contest','student','p','r1',10,'','cup',true,10000000,'cpp');
        INSERT INTO public.codenexus_v2_cpp_tasks(submission_id,attempt,result) VALUES ('contest',1,'"accepted"');
    "#).unwrap();
    let board = |store: &mut Store| {
        store
            .contest_scoreboard(&author, "cup")
            .unwrap()
            .unwrap()
            .rows[0]
            .solved
    };
    assert_eq!(board(&mut store), 1);
    let request = CorrectionRequest {
        context: CorrectionContext::Practice,
        problem_id: "p",
        original_revision: "r1",
        expected_judge_revision: "r1",
        judge_revision: "r2",
        key: "practice",
    };
    let assignment = CorrectionContext::Assignment {
        class_id: "roster:1:a:2026:10:1",
        assignment_id: "assignment",
    };
    assert_eq!(
        store
            .rejudge_with_correction(
                &admin,
                school,
                CorrectionRequest {
                    context: assignment,
                    judge_revision: "private",
                    ..request
                }
            )
            .unwrap(),
        CorrectionOutcome::NotFound
    );
    assert_eq!(
        store
            .rejudge_with_correction(&admin, school, request)
            .unwrap(),
        CorrectionOutcome::NotFound
    );
    assert!(store
        .rejudge_with_correction(&student, site, request)
        .is_err());
    publish(&mut store, "r2", ProblemPublication::PublicNow);
    assert_eq!(
        store
            .rejudge_with_correction(&author, site, request)
            .unwrap(),
        CorrectionOutcome::Requeued { submissions: 1 }
    );
    assert!(!store.renew(&old, 60).unwrap());
    assert!(store.renew_and_claim_case(&old, 60, 0).unwrap().is_none());
    assert!(!store.finish(&old, RunResult::Accepted).unwrap());
    assert_eq!(board(&mut store), 1);
    let receipt = store
        .operational_submission(&author, site, &first)
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            receipt.revision.as_str(),
            receipt.judge_revision.as_str(),
            receipt.rejudge_count
        ),
        ("r1", "r2", 1)
    );
    let corrected = store.claim(60).unwrap().unwrap();
    assert!(corrected.attempt > old.attempt);
    assert_eq!(
        store
            .renew_and_claim_case(&corrected, 60, 0)
            .unwrap()
            .unwrap()
            .input,
        "r2"
    );
    assert!(store.finish(&corrected, RunResult::Accepted).unwrap());
    assert_eq!(
        store
            .rejudge_with_correction(&author, site, request)
            .unwrap(),
        CorrectionOutcome::AlreadyRequested { submissions: 1 }
    );
    assert!(store
        .rejudge_with_correction(
            &author,
            site,
            CorrectionRequest {
                judge_revision: "private",
                ..request
            }
        )
        .is_err());
    assert_eq!(
        store
            .rejudge_with_correction(
                &author,
                site,
                CorrectionRequest {
                    key: "stale",
                    ..request
                }
            )
            .unwrap(),
        CorrectionOutcome::RevisionChanged
    );
    assert!(store.claim(60).unwrap().is_none());
    let second = practice(&mut store, "r2", "second");
    let new = store.claim(60).unwrap().unwrap();
    assert_eq!(new.submission_id, second);
    assert_eq!(store.claim_case(&new, 0).unwrap().input, "r2");

    let contest_request = CorrectionRequest {
        context: CorrectionContext::Contest { contest_id: "cup" },
        key: "contest",
        ..request
    };
    assert_eq!(
        store
            .rejudge_with_correction(&author, site, contest_request)
            .unwrap(),
        CorrectionOutcome::Requeued { submissions: 1 }
    );
    assert_eq!(board(&mut store), 0);
    // The batch correction revokes the finished contest attempt, while the
    // practice attempt that was still running had no result to invalidate.
    let revoked = db
        .query_one(
            "SELECT payload FROM public.codenexus_v2_outbox
             WHERE event_type = 'submission.judgment_revoked.v1'",
            &[],
        )
        .unwrap();
    assert_eq!(
        revoked.get::<_, serde_json::Value>(0),
        serde_json::json!({"submission_id": "contest", "attempt": 1})
    );
    let problem = AuthorizedProblem::new(
        "p".into(),
        "r1".into(),
        SubmissionContext::Contest {
            contest_id: "cup".into(),
        },
        [Language::Cpp],
        [],
    )
    .unwrap();
    let formal = submit(
        &student,
        &problem,
        JobReceipt::new("contest-new".into(), 11).unwrap(),
        Language::Cpp,
        "int main() {}".into(),
    )
    .unwrap();
    store.enqueue_contest(&student, &formal).unwrap();
    for id in ["contest", "contest-new"] {
        let claim = store.claim_for(Language::Cpp, 60).unwrap().unwrap();
        assert_eq!(claim.submission_id, id);
        assert_eq!(store.claim_case(&claim, 0).unwrap().input, "r2");
        assert!(store.finish(&claim, RunResult::WrongAnswer).unwrap());
    }
    assert_eq!(board(&mut store), 0);

    let classroom = CorrectionRequest {
        context: assignment,
        key: "classroom",
        ..request
    };
    assert_eq!(
        store
            .rejudge_with_correction(&admin, school, classroom)
            .unwrap(),
        CorrectionOutcome::Requeued { submissions: 0 }
    );
    let problem = AuthorizedProblem::new(
        "p".into(),
        "r1".into(),
        SubmissionContext::ClassAssignment {
            class_id: "roster:1:a:2026:10:1".into(),
            assignment_id: "assignment".into(),
        },
        [Language::Python3],
        [],
    )
    .unwrap();
    let formal = submit(
        &student,
        &problem,
        JobReceipt::new("classroom-new".into(), 12).unwrap(),
        Language::Python3,
        "pass".into(),
    )
    .unwrap();
    store.enqueue_assignment(&student, &formal).unwrap();
    let claim = store.claim(60).unwrap().unwrap();
    assert_eq!(claim.submission_id, "classroom-new");
    assert_eq!(store.claim_case(&claim, 0).unwrap().input, "r2");
}
