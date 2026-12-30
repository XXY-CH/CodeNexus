//! Wire types and single-writer table ownership contracts shared across services.
pub mod ownership;
use serde::{Deserialize, Serialize};

pub const MAX_SOURCE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunResult {
    Accepted,
    WrongAnswer,
    TimeLimitExceeded,
    MemoryLimitExceeded,
    RuntimeError,
    CompilationError,
    OutputLimitExceeded,
    SystemError,
}

/// A committed judge attempt. Student data and source code stay in the core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionJudgedV1 {
    pub submission_id: String,
    pub attempt: i64,
    pub revision: String,
    pub verdict: RunResult,
    pub score_basis_points: Option<u16>,
}

impl SubmissionJudgedV1 {
    pub const EVENT_TYPE: &'static str = "submission.judged.v1";
}

/// The completed attempt cleared by a rejudge, including pre-outbox judgments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionJudgmentRevokedV1 {
    pub submission_id: String,
    pub attempt: i64,
}

impl SubmissionJudgmentRevokedV1 {
    pub const EVENT_TYPE: &'static str = "submission.judgment_revoked.v1";
}
