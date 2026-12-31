use std::process::Command;

use codenexus_core::{
    identity::Role,
    runtime::{
        poll::PollOutcome,
        store::{CaseState, JudgeFault, OperationScope, Store},
        RunResult, Subtask, TestCase,
    },
};
use codenexus_teaching::TeachingStore;
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires dedicated PostgreSQL and Python and C++ judge toolchains"]
fn real_workers_persist_partial_credit_for_practice_and_classwork() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    store
        .create_account("s", Role::Student, "test password")
        .unwrap();
    store
        .create_account("t", Role::Teacher, "test password")
        .unwrap();
    let student = store.open_session("s", "test password").unwrap();
    let teacher = store.open_session("t", "test password").unwrap().principal;
    store.set_site_operator("t", true).unwrap();
    let cases: Vec<_> = ["a", "b", "c"]
        .into_iter()
        .map(|s| TestCase {
            input: format!("{s}\n"),
            expected: format!("{s}\n"),
        })
        .collect();
    let subtask = |case_count, score_basis_points| Subtask {
        case_count,
        score_basis_points,
        depends_on: vec![],
    };
    let rules = [subtask(2, 6000), subtask(1, 4000)];
    let limits = Default::default();
    assert!(store
        .publish_judge_package("p", "v", &cases, limits, &[subtask(1, 10000)])
        .is_err());
    assert!(store
        .publish_judge_package("p", "v", &cases, limits, &[subtask(3, 9999)])
        .is_err());
    store
        .publish_judge_package("p", "v", &cases, limits, &rules)
        .unwrap();
    store
        .publish_judge_package("p", "v", &cases, limits, &rules)
        .unwrap();
    assert!(store.publish("p", "v", &cases).is_err());
    store.publish("p", "legacy", &cases).unwrap();
    let mut dependent = subtask(1, 2000);
    dependent.depends_on.push(1);
    store
        .publish_judge_package(
            "p",
            "dag",
            &cases,
            limits,
            &[subtask(1, 3000), subtask(1, 5000), dependent],
        )
        .unwrap();
    let draft = codenexus_core::runtime::store::PublicProblem {
        problem_id: "author-p",
        revision: "v",
        title: "subtask example",
        statement: "echo",
        tags: &[],
        samples: &[],
        difficulty: codenexus_core::progression::Difficulty::Basic,
    };
    store
        .save_problem_draft_with_scoring(&teacher, draft, &cases, limits, &rules)
        .unwrap();
    assert_eq!(
        store
            .problem_draft(&teacher, "author-p", "v")
            .unwrap()
            .unwrap()
            .subtasks,
        rules
    );
    store
        .publish_problem_draft(
            &teacher,
            "author-p",
            "v",
            codenexus_core::runtime::store::catalog::ProblemPublication::Scoped,
        )
        .unwrap();
    assert_eq!(
        store
            .authored_problem_version(&teacher, "author-p", "v")
            .unwrap()
            .unwrap()
            .subtasks,
        rules
    );
    let mut db = Client::connect(&url, NoTls).unwrap();
    db.batch_execute("INSERT INTO public.codenexus_v2_public_catalog(problem_id,revision,title,statement,difficulty,tags,samples)
        VALUES ('p','v','P','P','basic','{}','[]');
        INSERT INTO public.codenexus_v2_assignments(class_id,assignment_id,problem_id,revision,deadline,students,teachers) VALUES ('class','a','p','v',100,ARRAY['s'],ARRAY['t']);").unwrap();
    let python = "s=input(); print(s if s != 'b' else 'no')";
    let cpp = "#include <iostream>\nint main(){char c; std::cin>>c; std::cout<<(c=='c'?'x':c);}";
    for (id, language, revision, source, class, time) in [
        ("public", "python3", "v", python, false, 10i64),
        ("legacy", "python3", "legacy", python, false, 11),
        ("dag", "python3", "dag", python, false, 14),
        ("low", "python3", "v", python, true, 12),
        ("high", "cpp", "v", cpp, true, 13),
    ] {
        db.execute("INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,class_id,assignment_id,language) VALUES ($1,'s','p',$2,$3,$4,$5,$6,$7)", &[&id,&revision,&time,&source.as_bytes(),&class.then_some("class"),&class.then_some("a"),&language]).unwrap();
        let table = if language == "cpp" {
            "public.codenexus_v2_cpp_tasks"
        } else {
            "public.codenexus_v2_tasks"
        };
        db.execute(
            &format!("INSERT INTO {table}(submission_id) VALUES($1)"),
            &[&id],
        )
        .unwrap();
    }
    let worker = || {
        let output = Command::new(env!("CARGO_BIN_EXE_codenexus-worker"))
            .arg("--drain")
            .env("CODENEXUS_DATABASE_URL", &url)
            .env("CODENEXUS_WORKER_CONCURRENCY", "2")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    worker();
    for (id, verdicts) in [
        (
            "public",
            [
                Some(RunResult::Accepted),
                Some(RunResult::WrongAnswer),
                Some(RunResult::Accepted),
            ],
        ),
        (
            "dag",
            [
                Some(RunResult::Accepted),
                Some(RunResult::WrongAnswer),
                None,
            ],
        ),
        (
            "legacy",
            [
                Some(RunResult::Accepted),
                Some(RunResult::WrongAnswer),
                None,
            ],
        ),
        (
            "high",
            [
                Some(RunResult::Accepted),
                Some(RunResult::Accepted),
                Some(RunResult::WrongAnswer),
            ],
        ),
    ] {
        let details = store
            .own_judge_details(&student.principal, id)
            .unwrap()
            .unwrap();
        assert_eq!(details.attempt, 1);
        assert_eq!(
            details.revision,
            if matches!(id, "legacy" | "dag") {
                id
            } else {
                "v"
            }
        );
        assert_eq!(details.cases.len(), verdicts.len());
        for (index, (case, verdict)) in details.cases.iter().zip(verdicts).enumerate() {
            assert_eq!(case.case_index, index);
            assert_eq!(case.verdict, verdict);
            if verdict.is_some() {
                assert_eq!(case.state, CaseState::Judged);
                assert!(case.elapsed_ms.is_some());
                if std::env::var("CODENEXUS_VERIFY_CASE_MEMORY").is_ok() {
                    assert!(
                        case.peak_memory_bytes.is_some_and(|bytes| bytes > 0),
                        "{id} {index}"
                    );
                }
            } else {
                assert_eq!(case.state, CaseState::Skipped);
                assert_eq!(case.elapsed_ms, None);
                assert_eq!(case.learner_wall_ms, None);
                assert_eq!(case.peak_memory_bytes, None);
            }
        }
    }
    assert!(store.own_judge_details(&teacher, "high").unwrap().is_none());
    assert!(store
        .assignment_judge_history(&student.principal, "class", "a", "high")
        .unwrap()
        .is_empty());
    let first = store
        .assignment_judge_history(&teacher, "class", "a", "high")
        .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].groups[0].earned_basis_points, Some(6000));
    assert_eq!(first[0].groups[1].earned_basis_points, Some(0));
    assert!(store
        .assignment_judge_history(&teacher, "class", "other", "high")
        .unwrap()
        .is_empty());
    let lookup =
        |store: &mut Store, id: &str| store.status(&student.principal, id).unwrap().unwrap();
    for (id, points) in [
        ("public", 4000),
        ("legacy", 0),
        ("dag", 3000),
        ("low", 4000),
        ("high", 6000),
    ] {
        let status = lookup(&mut store, id);
        assert_eq!(
            (status.result, status.score_basis_points),
            (Some(RunResult::WrongAnswer), Some(points)),
            "{id}"
        );
    }
    assert!(
        matches!(store.status_batch(&[(&student.token,"public")]).unwrap().as_slice(), [PollOutcome::Found(s)] if s.score_basis_points==Some(4000))
    );
    let history = store
        .submission_history(&student.principal, None, 10)
        .unwrap()
        .entries;
    assert_eq!(
        history
            .iter()
            .find(|row| row.submission_id == "high")
            .unwrap()
            .score_basis_points,
        Some(6000)
    );
    assert_eq!(store.public_solved_count(&student.principal).unwrap(), 0);
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let grade = teaching
        .assignment_report(&teacher, "class", "a")
        .unwrap()
        .unwrap()
        .learners
        .remove(0)
        .on_time
        .unwrap();
    assert_eq!(
        (grade.submission_id.as_str(), grade.score_basis_points),
        ("high", 6000)
    );
    store
        .rejudge_submission(&teacher, OperationScope::Site, "high", "appeal")
        .unwrap();
    assert!(lookup(&mut store, "high").score_basis_points.is_none());
    assert!(store
        .own_judge_details(&student.principal, "high")
        .unwrap()
        .is_none());
    worker();
    let history = store
        .operational_judge_history(&teacher, OperationScope::Site, "high")
        .unwrap();
    assert_eq!(
        history
            .iter()
            .map(|details| details.attempt)
            .collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(history[1], first[0]);
    store
        .rejudge_submission(&teacher, OperationScope::Site, "high", "manual")
        .unwrap();
    let claim = store
        .claim_for(codenexus_core::ide::Language::Cpp, 60)
        .unwrap()
        .unwrap();
    store
        .rejudge_submission(&teacher, OperationScope::Site, "high", "superseding")
        .unwrap();
    let mut stale_details = first[0].clone();
    stale_details.attempt = claim.attempt;
    assert!(!store
        .finish_judged(&claim, &stale_details, JudgeFault::Unspecified, None)
        .unwrap());
    let claim = store
        .claim_for(codenexus_core::ide::Language::Cpp, 60)
        .unwrap()
        .unwrap();
    assert!(store
        .finish_scored(&claim, RunResult::WrongAnswer, 5000)
        .is_err());
    assert!(store
        .finish_scored(&claim, RunResult::WrongAnswer, 6000)
        .unwrap());
    assert!(store
        .own_judge_details(&student.principal, "high")
        .unwrap()
        .is_none());
    assert!(store
        .finish_scored(&claim, RunResult::WrongAnswer, 6000)
        .unwrap());
    assert!(!store
        .finish_scored(&claim, RunResult::WrongAnswer, 4000)
        .unwrap());
    store
        .rejudge_submission(&teacher, OperationScope::Site, "public", "again")
        .unwrap();
    let claim = store.claim(60).unwrap().unwrap();
    assert!(store.finish(&claim, RunResult::Accepted).unwrap());
    assert_eq!(store.public_solved_count(&student.principal).unwrap(), 1);
    assert_eq!(lookup(&mut store, "public").score_basis_points, Some(10000));
}
