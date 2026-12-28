use std::collections::{BTreeMap, BTreeSet};

use crate::identity::Principal;
use crate::judging::{ClaimError, FinishStatus, Lease, Outcome, Submission, SubmissionContext};

pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
pub const MAX_PUBLIC_SAMPLE_BYTES: usize = 64 * 1024;
pub const MAX_PREVIEW_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Language {
    Python3,
    Cpp,
    C11,
    Cpp20,
    Java,
    Rust,
    Go,
    NodeJs,
    PyPy3,
}

impl Language {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Python3 => "python3",
            Self::Cpp => "cpp",
            Self::C11 => "c11",
            Self::Cpp20 => "cpp20",
            Self::Java => "java",
            Self::Rust => "rust",
            Self::Go => "go",
            Self::NodeJs => "nodejs",
            Self::PyPy3 => "pypy3",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "python3" => Some(Self::Python3),
            "cpp" => Some(Self::Cpp),
            "c11" => Some(Self::C11),
            "cpp20" => Some(Self::Cpp20),
            "java" => Some(Self::Java),
            "rust" => Some(Self::Rust),
            "go" => Some(Self::Go),
            "nodejs" => Some(Self::NodeJs),
            "pypy3" => Some(Self::PyPy3),
            _ => None,
        }
    }

    pub const fn is_interpreted(self) -> bool {
        matches!(self, Self::Python3 | Self::NodeJs | Self::PyPy3)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdeError {
    InvalidProblem,
    InvalidSample,
    DuplicateSample,
    UnknownSample,
    InvalidJobId,
    LanguageDisabled,
    EmptySource,
    SourceTooLarge,
}

impl std::fmt::Display for IdeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for IdeError {}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PublicSample {
    id: String,
    input: String,
    expected: String,
}

impl PublicSample {
    pub fn new(id: String, input: String, expected: String) -> Result<Self, IdeError> {
        if id.trim().is_empty()
            || input.len() > MAX_PUBLIC_SAMPLE_BYTES
            || expected.len() > MAX_PUBLIC_SAMPLE_BYTES
        {
            return Err(IdeError::InvalidSample);
        }
        Ok(Self {
            id,
            input,
            expected,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn input(&self) -> &str {
        &self.input
    }

    pub fn expected(&self) -> &str {
        &self.expected
    }
}

/// The application resolves the problem revision and authorizes this context
/// for the authenticated principal before invoking the IDE entry points.
#[derive(Debug)]
pub struct AuthorizedProblem {
    id: String,
    revision: String,
    context: SubmissionContext,
    languages: BTreeSet<Language>,
    public_samples: BTreeMap<String, PublicSample>,
}

impl AuthorizedProblem {
    pub fn new(
        id: String,
        revision: String,
        context: SubmissionContext,
        languages: impl IntoIterator<Item = Language>,
        public_samples: impl IntoIterator<Item = PublicSample>,
    ) -> Result<Self, IdeError> {
        let valid_context = match &context {
            SubmissionContext::PublicPractice => true,
            SubmissionContext::ClassAssignment {
                class_id,
                assignment_id,
            } => !class_id.trim().is_empty() && !assignment_id.trim().is_empty(),
            SubmissionContext::Contest { contest_id } => !contest_id.trim().is_empty(),
        };
        if id.trim().is_empty() || revision.trim().is_empty() || !valid_context {
            return Err(IdeError::InvalidProblem);
        }
        let mut samples = BTreeMap::new();
        for sample in public_samples {
            if samples.insert(sample.id.clone(), sample).is_some() {
                return Err(IdeError::DuplicateSample);
            }
        }
        Ok(Self {
            id,
            revision,
            context,
            languages: languages.into_iter().collect(),
            public_samples: samples,
        })
    }

    fn validate_source(&self, language: Language, source: &str) -> Result<(), IdeError> {
        if !self.languages.contains(&language) {
            return Err(IdeError::LanguageDisabled);
        }
        if source.len() > MAX_SOURCE_BYTES {
            return Err(IdeError::SourceTooLarge);
        }
        if source.trim().is_empty() {
            return Err(IdeError::EmptySource);
        }
        Ok(())
    }
}

/// The server assigns a unique job ID and records receipt time at ingress.
#[derive(Debug)]
pub struct JobReceipt {
    id: String,
    received_at: i64,
}

impl JobReceipt {
    pub fn new(id: String, received_at: i64) -> Result<Self, IdeError> {
        if id.trim().is_empty() {
            return Err(IdeError::InvalidJobId);
        }
        Ok(Self { id, received_at })
    }
}

#[derive(Debug)]
pub struct PublicSampleJob {
    receipt: JobReceipt,
    author_id: String,
    problem_id: String,
    problem_revision: String,
    context: SubmissionContext,
    language: Language,
    source: String,
    sample: PublicSample,
}

pub fn run_public_sample(
    principal: &Principal,
    problem: &AuthorizedProblem,
    receipt: JobReceipt,
    language: Language,
    source: String,
    sample_id: &str,
) -> Result<PublicSampleJob, IdeError> {
    problem.validate_source(language, &source)?;
    let sample = problem
        .public_samples
        .get(sample_id)
        .ok_or(IdeError::UnknownSample)?;
    Ok(PublicSampleJob {
        receipt,
        author_id: principal.id().to_owned(),
        problem_id: problem.id.clone(),
        problem_revision: problem.revision.clone(),
        context: problem.context.clone(),
        language,
        source,
        sample: sample.clone(),
    })
}

impl PublicSampleJob {
    pub fn id(&self) -> &str {
        &self.receipt.id
    }

    pub fn received_at(&self) -> i64 {
        self.receipt.received_at
    }

    pub fn author_id(&self) -> &str {
        &self.author_id
    }

    pub fn problem_id(&self) -> &str {
        &self.problem_id
    }

    pub fn problem_revision(&self) -> &str {
        &self.problem_revision
    }

    pub fn context(&self) -> &SubmissionContext {
        &self.context
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn sample(&self) -> &PublicSample {
        &self.sample
    }

    /// Project the worker's result for this job's one public sample.
    pub fn feedback<'a>(&'a self, result: PublicSampleResult<'a>) -> PublicSampleFeedback<'a> {
        let (status, actual) = match result {
            PublicSampleResult::Matched { actual } => (PublicSampleStatus::Matched, Some(actual)),
            PublicSampleResult::Mismatch { actual } => (PublicSampleStatus::Mismatch, Some(actual)),
            PublicSampleResult::Failed(failure) => (PublicSampleStatus::Failed(failure), None),
        };
        PublicSampleFeedback {
            sample_id: self.sample.id(),
            status,
            input: preview(self.sample.input()),
            expected: preview(self.sample.expected()),
            actual: actual.map(preview),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicSampleFailure {
    Compilation,
    Runtime,
    TimeLimit,
    MemoryLimit,
    OutputLimit,
    Infrastructure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicSampleResult<'a> {
    Matched { actual: &'a str },
    Mismatch { actual: &'a str },
    Failed(PublicSampleFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicSampleStatus {
    Matched,
    Mismatch,
    Failed(PublicSampleFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preview<'a> {
    pub text: &'a str,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicSampleFeedback<'a> {
    pub sample_id: &'a str,
    pub status: PublicSampleStatus,
    pub input: Preview<'a>,
    pub expected: Preview<'a>,
    pub actual: Option<Preview<'a>>,
}

fn preview(text: &str) -> Preview<'_> {
    let mut end = text.len().min(MAX_PREVIEW_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Preview {
        text: &text[..end],
        truncated: end < text.len(),
    }
}

#[derive(Debug)]
pub struct FormalSubmission {
    submission: Submission,
    problem_revision: String,
    language: Language,
    source: String,
}

pub fn submit(
    principal: &Principal,
    problem: &AuthorizedProblem,
    receipt: JobReceipt,
    language: Language,
    source: String,
) -> Result<FormalSubmission, IdeError> {
    problem.validate_source(language, &source)?;
    Ok(FormalSubmission {
        submission: Submission::new(
            receipt.id,
            principal.id(),
            &problem.id,
            problem.context.clone(),
            receipt.received_at,
        ),
        problem_revision: problem.revision.clone(),
        language,
        source,
    })
}

impl FormalSubmission {
    pub fn submission(&self) -> &Submission {
        &self.submission
    }

    pub fn problem_revision(&self) -> &str {
        &self.problem_revision
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn claim(&mut self, now: i64, duration: i64) -> Result<Lease, ClaimError> {
        self.submission.claim(now, duration)
    }

    pub fn finish(&mut self, lease: &Lease, now: i64, outcome: Outcome) -> FinishStatus {
        self.submission.finish(lease, now, outcome)
    }

    pub fn expire(&mut self, now: i64) -> bool {
        self.submission.expire(now)
    }

    pub fn requeue(&mut self) -> bool {
        self.submission.requeue()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{hash_password, login, AccountRecord};
    use crate::judging::{JudgeResult, SubmissionState, Verdict};

    fn authenticated_student() -> Principal {
        let hash = hash_password("example").unwrap();
        login(
            &AccountRecord {
                id: "student-42",
                enabled: true,
                role: "student",
                password_hash: &hash,
            },
            "example",
        )
        .unwrap()
    }

    fn sample() -> PublicSample {
        PublicSample::new("one".into(), "1\n".into(), "2\n".into()).unwrap()
    }

    fn problem() -> AuthorizedProblem {
        AuthorizedProblem::new(
            "addition".into(),
            "r3".into(),
            SubmissionContext::ClassAssignment {
                class_id: "class-1".into(),
                assignment_id: "assignment-a".into(),
            },
            [Language::Python3],
            [sample()],
        )
        .unwrap()
    }

    fn receipt(id: &str) -> JobReceipt {
        JobReceipt::new(id.into(), 1000).unwrap()
    }

    #[test]
    fn formal_submission_preserves_original_source_and_authenticated_metadata() {
        let principal = authenticated_student();
        let problem = problem();
        let source = "# \u{03bb}\r\nprint(2)  \r\n";
        let mut job = submit(
            &principal,
            &problem,
            receipt("submission-1"),
            Language::Python3,
            source.into(),
        )
        .unwrap();
        assert_eq!(job.source(), source);
        assert_eq!(job.language(), Language::Python3);
        assert_eq!(job.problem_revision(), "r3");
        assert_eq!(job.submission().id(), "submission-1");
        assert_eq!(job.submission().learner_id(), "student-42");
        assert_eq!(job.submission().problem_id(), "addition");
        assert_eq!(job.submission().context(), &problem.context);
        assert_eq!(job.submission().received_at(), 1000);
        assert_eq!(job.submission().state(), &SubmissionState::Queued);

        let lease = job.claim(1000, 10).unwrap();
        let result = JudgeResult::new(Verdict::Accepted, JudgeResult::FULL_SCORE).unwrap();
        assert_eq!(
            job.finish(&lease, 1001, Outcome::Judged(result)),
            FinishStatus::Applied
        );
        assert_eq!(job.submission().result(), Some(result));
        assert!(job.requeue());
        assert_eq!(job.source(), source);
        assert_eq!(job.submission().received_at(), 1000);
    }

    #[test]
    fn public_sample_feedback_only_uses_the_selected_public_sample() {
        let principal = authenticated_student();
        let job = run_public_sample(
            &principal,
            &problem(),
            receipt("sample-job"),
            Language::Python3,
            "print(2)\n".into(),
            "one",
        )
        .unwrap();
        assert_eq!(job.author_id(), principal.id());
        assert_eq!(job.id(), "sample-job");
        assert_eq!(job.sample().id(), "one");
        let matched = job.feedback(PublicSampleResult::Matched { actual: "2\n" });
        assert_eq!(matched.status, PublicSampleStatus::Matched);
        assert_eq!(matched.actual.unwrap().text, "2\n");
        let output = "x".repeat(MAX_PREVIEW_BYTES - 1) + "\u{03bb}";
        let mismatch = job.feedback(PublicSampleResult::Mismatch { actual: &output });
        assert_eq!(mismatch.status, PublicSampleStatus::Mismatch);
        assert_eq!(mismatch.input.text, "1\n");
        assert_eq!(mismatch.expected.text, "2\n");
        assert_eq!(
            mismatch.actual,
            Some(Preview {
                text: &output[..MAX_PREVIEW_BYTES - 1],
                truncated: true,
            })
        );
        let failure = job.feedback(PublicSampleResult::Failed(PublicSampleFailure::Compilation));
        assert_eq!(
            failure.status,
            PublicSampleStatus::Failed(PublicSampleFailure::Compilation)
        );
        assert_eq!(failure.actual, None);
    }

    #[test]
    fn ide_rejects_unknown_samples_and_invalid_source() {
        let principal = authenticated_student();
        let problem = problem();
        for (language, source, error) in [
            (Language::Cpp, "x".into(), IdeError::LanguageDisabled),
            (Language::Python3, " \n".into(), IdeError::EmptySource),
            (
                Language::Python3,
                "x".repeat(MAX_SOURCE_BYTES + 1),
                IdeError::SourceTooLarge,
            ),
        ] {
            assert_eq!(
                submit(
                    &principal,
                    &problem,
                    receipt("submission"),
                    language,
                    source.clone()
                )
                .unwrap_err(),
                error
            );
            assert_eq!(
                run_public_sample(
                    &principal,
                    &problem,
                    receipt("sample"),
                    language,
                    source,
                    "one"
                )
                .unwrap_err(),
                error
            );
        }
        assert_eq!(
            run_public_sample(
                &principal,
                &problem,
                receipt("sample"),
                Language::Python3,
                "print(2)".into(),
                "hidden"
            )
            .unwrap_err(),
            IdeError::UnknownSample
        );
        assert_eq!(
            PublicSample::new(" ".into(), "".into(), "".into()).unwrap_err(),
            IdeError::InvalidSample
        );
        assert_eq!(
            AuthorizedProblem::new(
                "p".into(),
                "r".into(),
                SubmissionContext::PublicPractice,
                [Language::Cpp],
                [sample(), sample()]
            )
            .unwrap_err(),
            IdeError::DuplicateSample
        );
    }
}
