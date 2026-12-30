use codenexus_core::{
    ide::Language,
    identity::{Principal, Role},
    runtime::{
        store::{OperationScope, PracticeReceipt, Store},
        RunResult,
    },
};
use codenexus_learning::LearningStore;
use postgres::{Client, NoTls};

fn account(store: &mut Store, id: &str, role: Role) -> Principal {
    store.create_account(id, role, "fixture password").unwrap();
    store
        .open_session(id, "fixture password")
        .unwrap()
        .principal
}

fn finish(store: &mut Store, submission: &str, verdict: RunResult) {
    let claim = store.claim(60).unwrap().unwrap();
    assert_eq!(claim.submission_id, submission);
    assert!(store.finish(&claim, verdict).unwrap());
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn learning_reconciles_rejudges_and_keeps_review_notes_while_events_lag() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut learning = LearningStore::connect(&url).unwrap();
    let instructor = account(&mut store, "teacher", Role::Teacher);
    store.set_site_operator(instructor.id(), true).unwrap();
    let learner = account(&mut store, "learner", Role::Student);
    let mut db = Client::connect(&url, NoTls).unwrap();
    db.batch_execute(r#"
        INSERT INTO public.codenexus_v2_problem_versions(problem_id, revision, cases)
            VALUES ('p', 'v1', '[{"input":"","expected":"1"}]');
        INSERT INTO public.codenexus_v2_public_catalog(problem_id,revision,title,statement,difficulty,tags,samples)
            VALUES ('p','v1','One','Print one','basic',ARRAY['math'],'[]');
    "#).unwrap();
    let submit = |store: &mut Store, key| match store
        .submit_public_practice(&learner, "p", "v1", key, Language::Python3, "print(1)")
        .unwrap()
    {
        PracticeReceipt::Queued(id) => id,
        _ => panic!("expected a new submission"),
    };
    let first = submit(&mut store, "first");
    finish(&mut store, &first, RunResult::WrongAnswer);
    assert_eq!(
        learning
            .list_wrong_book(&learner, None)
            .unwrap()
            .total_active,
        1
    );
    assert_eq!(store.deliver_judge_events(10).unwrap(), 1);
    assert_eq!(
        learning.list_wrong_book(&learner, None).unwrap().entries[0].fail_count,
        1
    );

    // No consumer is running when a teacher retracts the only failed attempt.
    store
        .rejudge_submission(&instructor, OperationScope::Site, &first, "fix")
        .unwrap();
    assert_eq!(
        learning
            .list_wrong_book(&learner, None)
            .unwrap()
            .total_active,
        0
    );
    assert_eq!(
        learning.knowledge_mastery(&learner).unwrap().attempted_tags,
        0
    );
    finish(&mut store, &first, RunResult::Accepted);
    assert_eq!(
        learning
            .knowledge_mastery(&learner)
            .unwrap()
            .solved_problems,
        1
    );
    assert_eq!(store.deliver_judge_events(1).unwrap(), 1);
    assert_eq!(
        learning
            .knowledge_mastery(&learner)
            .unwrap()
            .solved_problems,
        1
    );
    assert_eq!(store.deliver_judge_events(10).unwrap(), 1);
    assert!(learning
        .list_wrong_book(&learner, None)
        .unwrap()
        .entries
        .is_empty());

    let second = submit(&mut store, "second");
    finish(&mut store, &second, RunResult::TimeLimitExceeded);
    learning
        .update_wrong_book_entry(&learner, "p", Some("keep this"), Some("review"))
        .unwrap();
    store
        .rejudge_submission(&instructor, OperationScope::Site, &second, "rescore")
        .unwrap();
    finish(&mut store, &second, RunResult::Accepted);
    assert_eq!(store.deliver_judge_events(10).unwrap(), 3);
    let book = learning.list_wrong_book(&learner, None).unwrap();
    assert_eq!(book.entries.len(), 1);
    let entry = &book.entries[0];
    assert_eq!(entry.notes, "keep this");
    assert_eq!(entry.review_stage, 1);
    assert_eq!(entry.fail_count, 0);
    assert_eq!(entry.last_verdict, "manual");
    assert_eq!(
        learning.knowledge_mastery(&learner).unwrap().tags[0].pass_rate_bp,
        10000
    );
}
