//! Owner-visible status for the formal submission detail page.
use crate::ide::{PublicSampleFeedback, PublicSampleJob, PublicSampleResult};
use crate::identity::Principal;
use crate::judging::{Outcome, Submission, SubmissionState, Verdict};
use serde::Serialize;

pub struct SampleComparison<'a> {
    pub feedback: PublicSampleFeedback<'a>,
    pub first_different_line: Option<usize>,
}

/// Default text checker for successful public sample runs. Ignore CRLF vs LF
/// and an optional final newline. Spaces and additional blank lines matter.
/// Custom checkers can supply their own verdict to PublicSampleJob::feedback.
pub fn compare_sample_output<'a>(
    job: &'a PublicSampleJob,
    actual: &'a str,
) -> SampleComparison<'a> {
    let mut expected_lines = job.sample().expected().lines();
    let mut actual_lines = actual.lines();
    let mut line = 1;
    let first_different_line = loop {
        match (expected_lines.next(), actual_lines.next()) {
            (None, None) => break None,
            (Some(a), Some(b)) if a == b => line += 1,
            _ => break Some(line),
        }
    };
    let result = if first_different_line.is_some() {
        PublicSampleResult::Mismatch { actual }
    } else {
        PublicSampleResult::Matched { actual }
    };
    SampleComparison {
        feedback: job.feedback(result),
        first_different_line,
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Queued,
    Judging,
    Judged,
    SystemError,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SubmissionFeedback<'a> {
    pub submission_id: &'a str,
    pub phase: Phase,
    pub label: &'static str,
    pub hint: &'static str,
    /// 10000 means full credit. Only a judged result carries a score.
    pub score_basis_points: Option<u16>,
}

pub fn submission_feedback<'a>(
    viewer: &Principal,
    submission: &'a Submission,
) -> Option<SubmissionFeedback<'a>> {
    if viewer.id() != submission.learner_id() {
        return None;
    }
    let (phase, label, hint) = match submission.state() {
        SubmissionState::Queued => (Phase::Queued, "等待判题", "提交已收到，可凭编号返回查看。"),
        SubmissionState::Running(_) => (
            Phase::Judging,
            "正在判题",
            "正在处理本次提交，请稍后查看结果。",
        ),
        SubmissionState::Finished(Outcome::SystemFailure(_)) => (
            Phase::SystemError,
            "判题服务异常",
            "本次没有计分，请保留提交编号以便重试。",
        ),
        SubmissionState::Finished(Outcome::Judged(result)) => {
            let (label, hint) = match result.verdict() {
                Verdict::Accepted => ("通过", "本次提交已通过全部测试。"),
                Verdict::Partial => ("部分通过", "检查边界条件和不同规模的输入。"),
                Verdict::WrongAnswer => ("答案错误", "可先运行公开样例，对照预期输出和实际输出。"),
                Verdict::CompilationError => ("编译错误", "请确认语言选择，并检查源码语法。"),
                Verdict::RuntimeError => ("运行错误", "请检查数组下标、除零等运行时错误。"),
                Verdict::TimeLimitExceeded => ("超出时间限制", "请检查循环终止条件和算法复杂度。"),
                Verdict::MemoryLimitExceeded => ("超出内存限制", "请检查数组大小和递归深度。"),
                Verdict::OutputLimitExceeded => {
                    ("超出输出限制", "请检查输出循环和多余的调试信息。")
                }
            };
            (Phase::Judged, label, hint)
        }
    };
    Some(SubmissionFeedback {
        submission_id: submission.id(),
        phase,
        label,
        hint,
        score_basis_points: submission.result().map(|r| r.score()),
    })
}
