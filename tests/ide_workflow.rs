use codenexus_core::feedback::{compare_sample_output, submission_feedback, Phase};
use codenexus_core::ide::{
    run_public_sample, submit, AuthorizedProblem, JobReceipt, Language, PublicSample,
};
use codenexus_core::identity::{hash_password, login, AccountRecord};
use codenexus_core::judging::{JudgeResult, Outcome, SubmissionContext, SystemFailure, Verdict};

#[test]
fn owner_can_try_sample_then_follow_a_scored_submission_through_recovery() {
    let hash = hash_password("example password").unwrap();
    let as_student = |id| {
        login(
            &AccountRecord {
                id,
                role: "student",
                enabled: true,
                password_hash: &hash,
            },
            "example password",
        )
        .unwrap()
    };
    let owner = as_student("s1");
    let other = as_student("s2");
    let problem = AuthorizedProblem::new(
        "p".into(),
        "revision-2".into(),
        SubmissionContext::PublicPractice,
        [Language::Python3],
        [PublicSample::new("one".into(), "".into(), "a\nb\n".into()).unwrap()],
    )
    .unwrap();
    let receipt = |id: &str| JobReceipt::new(id.into(), 0).unwrap();
    let sample = run_public_sample(
        &owner,
        &problem,
        receipt("trial"),
        Language::Python3,
        "print('a')".into(),
        "one",
    )
    .unwrap();
    for (actual, line) in [
        ("a\r\nb", None),
        ("a\n", Some(2)),
        ("a\nb \n", Some(2)),
        ("a\nb\n\n", Some(3)),
    ] {
        assert_eq!(
            compare_sample_output(&sample, actual).first_different_line,
            line
        );
    }

    let mut formal = submit(
        &owner,
        &problem,
        receipt("official"),
        Language::Python3,
        "print('a')".into(),
    )
    .unwrap();
    assert!(submission_feedback(&other, formal.submission()).is_none());
    assert_eq!(
        submission_feedback(&owner, formal.submission())
            .unwrap()
            .phase,
        Phase::Queued
    );
    let attempt = formal.claim(1, 5).unwrap();
    assert_eq!(
        submission_feedback(&owner, formal.submission())
            .unwrap()
            .phase,
        Phase::Judging
    );
    formal.finish(
        &attempt,
        2,
        Outcome::SystemFailure(SystemFailure::Infrastructure),
    );
    let failed = submission_feedback(&owner, formal.submission()).unwrap();
    assert_eq!(
        (failed.phase, failed.score_basis_points),
        (Phase::SystemError, None)
    );
    assert!(formal.requeue());
    let retry = formal.claim(3, 5).unwrap();
    formal.finish(
        &retry,
        4,
        Outcome::Judged(JudgeResult::new(Verdict::WrongAnswer, 0).unwrap()),
    );
    let judged = submission_feedback(&owner, formal.submission()).unwrap();
    assert_eq!(
        (
            judged.phase,
            judged.score_basis_points,
            judged.submission_id
        ),
        (Phase::Judged, Some(0), "official")
    );
}
