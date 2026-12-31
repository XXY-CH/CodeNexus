use codenexus_core::{
    ide::PublicSample,
    identity::Role,
    judging::SubmissionContext,
    progression::Difficulty,
    runtime::{
        store::{
            catalog::ProblemPublication, ContestDefinition, ContestProblem, PublicProblem, Store,
        },
        TestCase,
    },
};
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn authored_drafts_public_release_and_scoped_revision_pins() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let mut principal = |id, role| {
        let password = "problem authoring test password";
        store.create_account(id, role, password).unwrap();
        store.open_session(id, password).unwrap().principal
    };
    let author = principal("author", Role::Teacher);
    let other = principal("other", Role::Teacher);
    let reader = principal("reader", Role::Student);
    let stranger = principal("stranger", Role::Student);
    let now: i64 = db
        .query_one(
            "SELECT floor(extract(epoch from statement_timestamp()))::bigint",
            &[],
        )
        .unwrap()
        .get(0);
    let samples =
        [PublicSample::new("demo".into(), "visible".into(), "visible result".into()).unwrap()];
    let problem = |revision, statement| PublicProblem {
        problem_id: "author-test",
        revision,
        title: "Echo",
        statement,
        difficulty: Difficulty::Basic,
        tags: &["io"],
        samples: &samples,
    };
    let limits = codenexus_core::runtime::runner::ExecutionLimits::new(900, 64)
        .unwrap()
        .with_time_policy(codenexus_core::runtime::runner::TimePolicy::LanguageV1);
    let mut cases = vec![
        TestCase {
            input: "hidden input".into(),
            expected: "hidden result".into(),
        };
        16
    ];
    cases.push(TestCase {
        input: "大".repeat(32_768),
        expected: "x".repeat(98_304),
    });
    let id = "author-test";
    assert!(store
        .save_problem_draft(&reader, problem("one", "old"), &cases)
        .is_err());
    store
        .save_problem_draft(&author, problem("one", ""), &[])
        .unwrap();
    assert!(store
        .publish_problem_draft(&author, id, "one", ProblemPublication::PublicNow)
        .is_err());
    assert!(store.problem_draft(&other, id, "one").unwrap().is_none());
    assert!(store.problem_draft(&reader, id, "one").is_err());
    assert!(store
        .save_problem_draft(&other, problem("two", "swap"), &cases)
        .is_err());
    store
        .save_problem_draft_with_limits(&author, problem("one", "old"), &cases, limits)
        .unwrap();
    assert_eq!(
        store
            .problem_draft(&author, id, "one")
            .unwrap()
            .unwrap()
            .hidden_cases,
        cases
    );
    store
        .publish_problem_draft(&author, id, "one", ProblemPublication::Scoped)
        .unwrap();
    store
        .publish_problem_draft(&author, id, "one", ProblemPublication::Scoped)
        .unwrap();
    assert!(store.public_problem(id).unwrap().is_none());
    assert!(store
        .publish_public_problem(problem("one", "swap"))
        .is_err());
    assert!(store
        .save_problem_draft(&author, problem("one", "swap"), &cases)
        .is_err());

    let contest_problems = [ContestProblem {
        problem_id: id,
        revision: "one",
    }];
    let contest = |contest_id| ContestDefinition {
        contest_id,
        starts_at: now + 60,
        ends_at: now + 7200,
        freeze_at: None,
        problems: &contest_problems,
    };
    assert!(store.publish_contest(&other, contest("intruder")).is_err());
    store
        .publish_contest(&author, contest("authored-contest"))
        .unwrap();
    store.register_contest(&reader, "authored-contest").unwrap();
    let contest_scope = SubmissionContext::Contest {
        contest_id: "authored-contest".into(),
    };
    assert!(store
        .scoped_problem(&reader, &contest_scope, id)
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .scoped_problem(&author, &contest_scope, id)
            .unwrap()
            .unwrap()
            .statement,
        "old"
    );
    db.execute(
        "UPDATE codenexus_v2_contests SET starts_at=$1 WHERE contest_id='authored-contest'",
        &[&(now - 60)],
    )
    .unwrap();
    assert!(store
        .scoped_problem(&stranger, &contest_scope, id)
        .unwrap()
        .is_none());
    let detail = store
        .scoped_problem(&reader, &contest_scope, id)
        .unwrap()
        .unwrap();
    assert_eq!(detail.limits, limits);
    let times = detail.language_time_ms.as_ref().unwrap();
    assert_eq!(times["cpp"], 900);
    assert_eq!(times["python3"], 6305);
    assert_eq!(store.authored_problem_ids(&author, None, 2).unwrap(), [id]);
    assert!(store
        .authored_problem_ids(&other, None, 2)
        .unwrap()
        .is_empty());
    assert!(store
        .authored_problem_version(&other, id, "one")
        .unwrap()
        .is_none());
    let version = store
        .authored_problem_version(&author, id, "one")
        .unwrap()
        .unwrap();
    assert_eq!(version.problem.limits, limits);
    assert_eq!(version.hidden_cases, cases);
    assert_eq!(detail.samples[0]["input"], "visible");
    assert!(!serde_json::to_string(&detail).unwrap().contains("hidden"));

    db.execute("INSERT INTO public.codenexus_v2_assignments(class_id,assignment_id,problem_id,revision,deadline,students,teachers)
        VALUES('year-class','hw',$1,'one',$2,ARRAY['reader'],ARRAY['author'])", &[&id,&now]).unwrap();
    assert!(store
        .publish_public_problem(problem("one", "legacy override"))
        .is_err());
    let homework = SubmissionContext::ClassAssignment {
        class_id: "year-class".into(),
        assignment_id: "hw".into(),
    };
    assert!(store
        .scoped_problem(&stranger, &homework, id)
        .unwrap()
        .is_none());
    assert!(store
        .scoped_problem(&other, &homework, id)
        .unwrap()
        .is_none());
    assert!(store
        .set_problem_publication(&other, id, "one", ProblemPublication::PublicNow)
        .is_err());
    store
        .set_problem_publication(&author, id, "one", ProblemPublication::PublicNow)
        .unwrap();
    store
        .publish_contest(&other, contest("public-reuse"))
        .unwrap();
    store
        .save_problem_draft(&author, problem("two", "new"), &cases)
        .unwrap();
    store
        .publish_problem_draft(&author, id, "two", ProblemPublication::PublicAt(now + 600))
        .unwrap();
    assert_eq!(store.public_problem(id).unwrap().unwrap().statement, "old");
    // Move the stored release across the database clock boundary. No scheduler runs.
    db.execute("UPDATE codenexus_v2_problem_statements SET public_at=statement_timestamp() WHERE problem_id=$1 AND revision='two'", &[&id]).unwrap();
    assert_eq!(store.public_problem(id).unwrap().unwrap().statement, "new");
    assert_eq!(
        store
            .scoped_problem(&reader, &homework, id)
            .unwrap()
            .unwrap()
            .statement,
        "old"
    );
    assert_eq!(
        store
            .scoped_problem(&reader, &contest_scope, id)
            .unwrap()
            .unwrap()
            .entry
            .revision,
        "one"
    );
    let revisions = store
        .teacher_problem_revisions(&author, id, None, 8)
        .unwrap();
    assert_eq!(revisions.len(), 2);
    assert!(revisions
        .iter()
        .all(|r| r.published && r.public_at.is_some()));
    assert!(store
        .teacher_problem_revisions(&other, id, None, 8)
        .unwrap()
        .is_empty());
    store
        .set_problem_publication(&author, id, "two", ProblemPublication::Scoped)
        .unwrap();
    assert_eq!(store.public_problem(id).unwrap().unwrap().statement, "old");
}
