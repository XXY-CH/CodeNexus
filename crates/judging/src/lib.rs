//! Pure submission lifecycle and scoring rules.
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmissionContext {
    PublicPractice,
    ClassAssignment {
        class_id: String,
        assignment_id: String,
    },
    Contest {
        contest_id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    WrongAnswer,
    TimeLimitExceeded,
    MemoryLimitExceeded,
    OutputLimitExceeded,
    RuntimeError,
    CompilationError,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JudgeResult {
    verdict: Verdict,
    score: u16,
}

impl JudgeResult {
    pub const FULL_SCORE: u16 = 10_000;

    pub fn new(verdict: Verdict, score: u16) -> Result<Self, InvalidScore> {
        let valid = match verdict {
            Verdict::Accepted => score == Self::FULL_SCORE,
            Verdict::Partial => (1..Self::FULL_SCORE).contains(&score),
            _ => score == 0,
        };
        valid.then_some(Self { verdict, score }).ok_or(InvalidScore)
    }

    pub fn verdict(self) -> Verdict {
        self.verdict
    }

    pub fn score(self) -> u16 {
        self.score
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidScore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemFailure {
    Infrastructure,
    InvalidJudgeOutput,
    LeaseExpired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Judged(JudgeResult),
    SystemFailure(SystemFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    submission_id: String,
    attempt: u64,
    issued_at: i64,
    expires_at: i64,
}

impl Lease {
    pub fn submission_id(&self) -> &str {
        &self.submission_id
    }

    pub fn attempt(&self) -> u64 {
        self.attempt
    }

    pub fn expires_at(&self) -> i64 {
        self.expires_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmissionState {
    Queued,
    Running(Lease),
    Finished(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimError {
    NotQueued,
    InvalidTime,
    AttemptsExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishStatus {
    Applied,
    Duplicate,
    Stale,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    id: String,
    learner_id: String,
    problem_id: String,
    context: SubmissionContext,
    received_at: i64,
    attempt: u64,
    state: SubmissionState,
    completed: Option<(Lease, Outcome)>,
}

impl Submission {
    /// Times are supplied by the coordinator in a consistent unit.
    pub fn new(
        id: impl Into<String>,
        learner_id: impl Into<String>,
        problem_id: impl Into<String>,
        context: SubmissionContext,
        received_at: i64,
    ) -> Self {
        Self {
            id: id.into(),
            learner_id: learner_id.into(),
            problem_id: problem_id.into(),
            context,
            received_at,
            attempt: 0,
            state: SubmissionState::Queued,
            completed: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn learner_id(&self) -> &str {
        &self.learner_id
    }

    pub fn problem_id(&self) -> &str {
        &self.problem_id
    }

    pub fn context(&self) -> &SubmissionContext {
        &self.context
    }

    pub fn received_at(&self) -> i64 {
        self.received_at
    }

    pub fn state(&self) -> &SubmissionState {
        &self.state
    }

    pub fn claim(&mut self, now: i64, duration: i64) -> Result<Lease, ClaimError> {
        if self.state != SubmissionState::Queued {
            return Err(ClaimError::NotQueued);
        }
        let expires_at = now
            .checked_add(duration)
            .filter(|&expiry| now >= self.received_at && expiry > now)
            .ok_or(ClaimError::InvalidTime)?;
        let attempt = self
            .attempt
            .checked_add(1)
            .ok_or(ClaimError::AttemptsExhausted)?;
        let lease = Lease {
            submission_id: self.id.clone(),
            attempt,
            issued_at: now,
            expires_at,
        };
        self.attempt = attempt;
        self.state = SubmissionState::Running(lease.clone());
        Ok(lease)
    }

    pub fn finish(&mut self, lease: &Lease, now: i64, outcome: Outcome) -> FinishStatus {
        if self
            .completed
            .as_ref()
            .is_some_and(|(previous, result)| previous == lease && *result == outcome)
        {
            return FinishStatus::Duplicate;
        }
        if !matches!(&self.state, SubmissionState::Running(active) if active == lease)
            || now < lease.issued_at
        {
            return FinishStatus::Stale;
        }
        if self.expire(now) {
            return FinishStatus::Expired;
        }
        self.state = SubmissionState::Finished(outcome);
        self.completed = Some((lease.clone(), outcome));
        FinishStatus::Applied
    }

    pub fn expire(&mut self, now: i64) -> bool {
        let SubmissionState::Running(lease) = &self.state else {
            return false;
        };
        if now < lease.expires_at {
            return false;
        }
        self.state = SubmissionState::Finished(Outcome::SystemFailure(SystemFailure::LeaseExpired));
        true
    }

    /// Queue a retry or rejudge. Projections exclude the old result immediately.
    pub fn requeue(&mut self) -> bool {
        if !matches!(self.state, SubmissionState::Finished(_)) {
            return false;
        }
        self.state = SubmissionState::Queued;
        self.completed = None;
        true
    }

    pub fn result(&self) -> Option<JudgeResult> {
        match self.state {
            SubmissionState::Finished(Outcome::Judged(result)) => Some(result),
            _ => None,
        }
    }
}

pub struct AssignmentScope<'a> {
    pub learner_id: &'a str,
    pub class_id: &'a str,
    pub assignment_id: &'a str,
    pub problem_id: &'a str,
    pub deadline: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AssignmentScores<'a> {
    pub has_submission: bool,
    pub on_time: Option<&'a Submission>,
    pub late: Option<&'a Submission>,
}

/// Split by receipt time, keeping the highest score and then the earliest receipt.
/// Submission ID breaks ties at the same score and receipt time.
pub fn assignment_scores<'a>(
    submissions: impl IntoIterator<Item = &'a Submission>,
    scope: AssignmentScope<'_>,
) -> AssignmentScores<'a> {
    let mut scores = AssignmentScores::default();
    let mut on_time = None;
    let mut late = None;
    for submission in submissions {
        if submission.learner_id() != scope.learner_id
            || submission.problem_id() != scope.problem_id
            || !matches!(submission.context(),
                SubmissionContext::ClassAssignment { class_id, assignment_id }
                if class_id == scope.class_id && assignment_id == scope.assignment_id)
        {
            continue;
        }
        scores.has_submission = true;
        let Some(result) = submission.result() else {
            continue;
        };
        let (best, slot) = if submission.received_at() <= scope.deadline {
            (&mut on_time, &mut scores.on_time)
        } else {
            (&mut late, &mut scores.late)
        };
        let rank = (
            std::cmp::Reverse(result.score()),
            submission.received_at(),
            submission.id(),
        );
        if best.is_none_or(|current| rank < current) {
            *best = Some(rank);
            *slot = Some(submission);
        }
    }
    scores
}

/// The caller supplies current public-problem visibility.
pub fn public_solved_count<'a>(
    submissions: impl IntoIterator<Item = &'a Submission>,
    learner_id: &str,
    is_public: impl Fn(&str) -> bool,
) -> usize {
    submissions
        .into_iter()
        .filter(|submission| {
            submission.learner_id() == learner_id
                && *submission.context() == SubmissionContext::PublicPractice
                && submission
                    .result()
                    .is_some_and(|result| result.verdict() == Verdict::Accepted)
                && is_public(submission.problem_id())
        })
        .map(Submission::problem_id)
        .collect::<BTreeSet<_>>()
        .len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepted() -> Outcome {
        Outcome::Judged(JudgeResult::new(Verdict::Accepted, JudgeResult::FULL_SCORE).unwrap())
    }

    fn wrong_answer() -> Outcome {
        Outcome::Judged(JudgeResult::new(Verdict::WrongAnswer, 0).unwrap())
    }

    fn assignment(class_id: &str) -> SubmissionContext {
        SubmissionContext::ClassAssignment {
            class_id: class_id.into(),
            assignment_id: "homework".into(),
        }
    }

    fn finish_submission(submission: &mut Submission, outcome: Outcome) {
        let lease = submission.claim(100, 10).unwrap();
        assert_eq!(
            submission.finish(&lease, 101, outcome),
            FinishStatus::Applied
        );
    }

    #[test]
    fn normalizes_scores() {
        assert!(JudgeResult::new(Verdict::Accepted, 9_999).is_err());
        assert!(JudgeResult::new(Verdict::Partial, 10_000).is_err());
        assert!(JudgeResult::new(Verdict::Partial, 0).is_err());
        assert!(JudgeResult::new(Verdict::RuntimeError, 1).is_err());
        assert_eq!(
            JudgeResult::new(Verdict::Partial, 4_000).unwrap().score(),
            4_000
        );
    }

    #[test]
    fn leases_fence_expiry_replay_and_cross_submission_results() {
        let mut first =
            Submission::new("one", "learner", "p", SubmissionContext::PublicPractice, 8);
        let mut second =
            Submission::new("two", "learner", "p", SubmissionContext::PublicPractice, 8);
        assert_eq!(first.claim(7, 5), Err(ClaimError::InvalidTime));
        let old = first.claim(8, 5).unwrap();
        let unrelated = second.claim(8, 5).unwrap();
        assert_eq!(
            first.finish(&unrelated, 10, accepted()),
            FinishStatus::Stale
        );
        assert_eq!(first.finish(&old, 13, accepted()), FinishStatus::Expired);
        assert_eq!(
            first.state(),
            &SubmissionState::Finished(Outcome::SystemFailure(SystemFailure::LeaseExpired))
        );
        assert!(first.requeue());
        let current = first.claim(14, 5).unwrap();
        assert!(current.attempt() > old.attempt());
        assert_eq!(first.finish(&old, 15, accepted()), FinishStatus::Stale);
        assert_eq!(
            first.finish(&current, 15, wrong_answer()),
            FinishStatus::Applied
        );
        assert_eq!(
            first.finish(&current, 20, wrong_answer()),
            FinishStatus::Duplicate
        );
        assert_eq!(first.finish(&current, 20, accepted()), FinishStatus::Stale);
        assert_eq!(first.result().unwrap().score(), 0);
    }

    #[test]
    fn assignment_uses_receipt_time_and_distinguishes_zero_from_missing() {
        let scope = || AssignmentScope {
            learner_id: "learner",
            class_id: "class",
            assignment_id: "homework",
            problem_id: "p",
            deadline: 10,
        };
        assert!(!assignment_scores([], scope()).has_submission);

        let mut on_time_a = Submission::new("a", "learner", "p", assignment("class"), 10);
        let mut on_time_b = Submission::new("b", "learner", "p", assignment("class"), 10);
        let mut late = Submission::new("c", "learner", "p", assignment("class"), 11);
        let mut unrelated = Submission::new("d", "learner", "p", assignment("other"), 8);
        let queued = assignment_scores([&on_time_a], scope());
        assert!(queued.has_submission);
        assert_eq!(queued.on_time, None);
        finish_submission(&mut on_time_a, wrong_answer());
        finish_submission(&mut on_time_b, wrong_answer());
        finish_submission(&mut late, accepted());
        finish_submission(&mut unrelated, accepted());

        let scores = assignment_scores([&late, &on_time_b, &unrelated, &on_time_a], scope());
        assert_eq!(scores.on_time, Some(&on_time_a));
        assert_eq!(scores.late, Some(&late));
    }

    #[test]
    fn public_growth_counts_each_visible_problem_once_and_reflects_rejudging() {
        let practice = |id, problem_id| {
            Submission::new(
                id,
                "learner",
                problem_id,
                SubmissionContext::PublicPractice,
                0,
            )
        };
        let mut first = practice("a", "p");
        let mut repeat = practice("b", "p");
        let mut hidden = practice("c", "hidden");
        let mut contest = Submission::new(
            "d",
            "learner",
            "contest",
            SubmissionContext::Contest {
                contest_id: "c".into(),
            },
            0,
        );
        for submission in [&mut first, &mut repeat, &mut hidden, &mut contest] {
            finish_submission(submission, accepted());
        }
        let is_public = |problem: &str| problem != "hidden";
        assert_eq!(
            public_solved_count([&first, &repeat, &hidden, &contest], "learner", is_public),
            1
        );
        assert!(first.requeue());
        finish_submission(&mut first, wrong_answer());
        assert!(repeat.requeue());
        assert_eq!(
            public_solved_count([&first, &repeat, &hidden, &contest], "learner", is_public),
            0
        );
    }
}
