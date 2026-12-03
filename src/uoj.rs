//! Normalization of historical submissions from the customized UOJ instance.

use crate::judging::{JudgeResult, Verdict};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SourceKey {
    pub instance: String,
    pub entity: SourceEntity,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SourceEntity {
    Submission(u32),
    User(String),
    Problem(u32),
    Contest(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSubmission {
    pub id: u32,
    pub problem_id: u32,
    pub contest_id: Option<u32>,
    pub submit_time: String,
    pub submitter: String,
    pub content: String,
    pub language: String,
    pub tot_size: i32,
    pub judge_time: Option<String>,
    pub result: Vec<u8>,
    pub status: String,
    pub result_error: Option<String>,
    pub score: Option<i32>,
    pub used_time: i32,
    pub used_memory: i32,
    pub is_hidden: i8,
    pub status_details: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PracticeEvidence {
    ConfirmedPublicPractice,
    Unconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoricalContext {
    PublicPractice,
    Contest,
    Unclassified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceLanguage {
    C,
    Cpp,
    Python3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Diagnostic {
    InvalidIdentity,
    UnconfirmedContext,
    ConflictingContext,
    InvalidVisibility,
    UnknownLanguage,
    UnknownStatus,
    UnfinishedJudgement,
    UnknownVerdict,
    MissingScore,
    IncompatibleScore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalSubmission {
    pub id: SourceKey,
    pub author: SourceKey,
    pub problem: SourceKey,
    pub contest: Option<SourceKey>,
    pub hidden: bool,
    pub context: HistoricalContext,
    pub language: Option<SourceLanguage>,
    pub judgement: Option<JudgeResult>,
    pub raw: SourceSubmission,
    pub diagnostics: Vec<Diagnostic>,
}

impl HistoricalSubmission {
    /// The caller checks current publication state and counts distinct problem keys per author.
    pub fn qualifies_for_public_solve(&self, problem_currently_public: bool) -> bool {
        problem_currently_public
            && !self.hidden
            && self.context == HistoricalContext::PublicPractice
            && self.judgement.map(JudgeResult::verdict) == Some(Verdict::Accepted)
    }
}

/// The caller supplies a decoder verified for the source instance's result format and score scale.
/// A UOJ score in 0..=100 is converted to the judging domain's basis points.
pub fn normalize_submission(
    instance: &str,
    row: SourceSubmission,
    practice: PracticeEvidence,
    decode_verdict: impl FnOnce(&SourceSubmission) -> Option<Verdict>,
) -> HistoricalSubmission {
    let key = |entity| SourceKey {
        instance: instance.to_owned(),
        entity,
    };
    let mut diagnostics = Vec::new();
    let invalid_identity = instance.trim().is_empty()
        || row.submitter.trim().is_empty()
        || row.id == 0
        || row.problem_id == 0
        || row.contest_id == Some(0);
    if invalid_identity {
        diagnostics.push(Diagnostic::InvalidIdentity);
    }
    let context = match (row.contest_id, practice) {
        (Some(_), PracticeEvidence::ConfirmedPublicPractice) => {
            diagnostics.push(Diagnostic::ConflictingContext);
            HistoricalContext::Contest
        }
        (Some(_), _) => HistoricalContext::Contest,
        (None, PracticeEvidence::ConfirmedPublicPractice) if !invalid_identity => {
            HistoricalContext::PublicPractice
        }
        (None, _) => {
            diagnostics.push(Diagnostic::UnconfirmedContext);
            HistoricalContext::Unclassified
        }
    };
    if !matches!(row.is_hidden, 0 | 1) {
        diagnostics.push(Diagnostic::InvalidVisibility);
    }
    let language = match row.language.as_str() {
        "C" => Some(SourceLanguage::C),
        "C++" | "C++11" | "C++17" | "C++20" => Some(SourceLanguage::Cpp),
        "Python3" => Some(SourceLanguage::Python3),
        _ => {
            diagnostics.push(Diagnostic::UnknownLanguage);
            None
        }
    };
    let judgement = match row.status.as_str() {
        "Judged" => historical_judgement(row.score, decode_verdict(&row), &mut diagnostics),
        "Waiting" | "Judging" => {
            diagnostics.push(Diagnostic::UnfinishedJudgement);
            None
        }
        _ => {
            diagnostics.push(Diagnostic::UnknownStatus);
            None
        }
    };
    HistoricalSubmission {
        id: key(SourceEntity::Submission(row.id)),
        author: key(SourceEntity::User(row.submitter.clone())),
        problem: key(SourceEntity::Problem(row.problem_id)),
        contest: row.contest_id.map(|id| key(SourceEntity::Contest(id))),
        hidden: row.is_hidden != 0,
        context,
        language,
        judgement,
        raw: row,
        diagnostics,
    }
}

fn historical_judgement(
    score: Option<i32>,
    verdict: Option<Verdict>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<JudgeResult> {
    let verdict = verdict.or_else(|| {
        diagnostics.push(Diagnostic::UnknownVerdict);
        None
    });
    let score = match score {
        Some(score @ 0..=100) => Some(score as u16 * (JudgeResult::FULL_SCORE / 100)),
        Some(_) => {
            diagnostics.push(Diagnostic::IncompatibleScore);
            None
        }
        None => {
            diagnostics.push(Diagnostic::MissingScore);
            None
        }
    };
    match JudgeResult::new(verdict?, score?) {
        Ok(judgement) => Some(judgement),
        Err(_) => {
            diagnostics.push(Diagnostic::IncompatibleScore);
            None
        }
    }
}

/// Decoder for the plain-text convention in app_uoj233.synthetic.sql.
pub fn decode_fixture_verdict(row: &SourceSubmission) -> Option<Verdict> {
    match row.result.as_slice() {
        b"Accepted" => Some(Verdict::Accepted),
        b"Wrong Answer" => Some(Verdict::WrongAnswer),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn fixture(id: u32, result: &[u8], score: i32) -> SourceSubmission {
        SourceSubmission {
            id,
            problem_id: 101,
            contest_id: None,
            submit_time: "2026-01-04 10:01:00".into(),
            submitter: "fixture_ada".into(),
            content: "print(7)".into(),
            language: "Python3".into(),
            tot_size: 8,
            judge_time: Some("2026-01-04 10:01:01".into()),
            result: result.to_vec(),
            status: "Judged".into(),
            result_error: None,
            score: Some(score),
            used_time: 10,
            used_memory: 1024,
            is_hidden: 0,
            status_details: String::new(),
        }
    }

    #[test]
    fn fixture_practice_can_be_counted_by_distinct_user_and_problem() {
        let mut wrong = fixture(301, b"Wrong Answer", 0);
        wrong.submitter = "fixture_lin".into();
        let mut contest = fixture(304, b"Accepted", 100);
        contest.problem_id = 102;
        contest.contest_id = Some(201);
        contest.is_hidden = 1;
        let rows = [
            wrong,
            fixture(302, b"Accepted", 100),
            fixture(303, b"Accepted", 100),
            contest,
        ];
        let normalized: Vec<_> = rows
            .into_iter()
            .map(|row| {
                let evidence = if row.id == 304 {
                    PracticeEvidence::Unconfirmed
                } else {
                    PracticeEvidence::ConfirmedPublicPractice
                };
                normalize_submission("fixture", row, evidence, decode_fixture_verdict)
            })
            .collect();
        let solved: BTreeSet<_> = normalized
            .iter()
            .filter(|row| row.qualifies_for_public_solve(true))
            .map(|row| (&row.author, &row.problem))
            .collect();
        assert_eq!(
            solved,
            BTreeSet::from([(&normalized[1].author, &normalized[1].problem)])
        );
        assert_eq!(normalized[3].id.entity, SourceEntity::Submission(304));
        assert_eq!(
            normalized[3].contest.as_ref().unwrap().entity,
            SourceEntity::Contest(201)
        );
        assert_eq!(normalized[3].problem.entity, SourceEntity::Problem(102));
        assert!(normalized[3].hidden);
        assert!(!normalized[1].qualifies_for_public_solve(false));
    }

    #[test]
    fn absent_contest_id_requires_independent_practice_evidence() {
        let row = fixture(302, b"Accepted", 100);
        let output = normalize_submission(
            "fixture",
            row,
            PracticeEvidence::Unconfirmed,
            decode_fixture_verdict,
        );
        assert_eq!(output.context, HistoricalContext::Unclassified);
        assert!(!output.qualifies_for_public_solve(true));
        assert_eq!(output.diagnostics, vec![Diagnostic::UnconfirmedContext]);
    }

    #[test]
    fn preserves_opaque_result_and_reports_unknown_values() {
        let mut row = fixture(302, b"\xff", 100);
        row.language = "CustomLang".into();
        row.is_hidden = -1;
        row.result_error = Some("custom error".into());
        let normalize = |row| {
            normalize_submission(
                "fixture",
                row,
                PracticeEvidence::ConfirmedPublicPractice,
                decode_fixture_verdict,
            )
        };
        let output = normalize(row.clone());
        assert_eq!(output.raw, row);
        assert!(output.hidden);
        assert_eq!(output.language, None);
        assert_eq!(output.judgement, None);
        assert_eq!(
            output.diagnostics,
            vec![
                Diagnostic::InvalidVisibility,
                Diagnostic::UnknownLanguage,
                Diagnostic::UnknownVerdict
            ]
        );

        row.status = "CustomStatus".into();
        let output = normalize(row.clone());
        assert_eq!(output.raw, row);
        assert!(output.diagnostics.contains(&Diagnostic::UnknownStatus));
        assert!(!output.qualifies_for_public_solve(true));
    }

    #[test]
    fn contradictory_score_or_context_cannot_award_public_credit() {
        let normalize = |row| {
            normalize_submission(
                "fixture",
                row,
                PracticeEvidence::ConfirmedPublicPractice,
                decode_fixture_verdict,
            )
        };
        let wrong_score = normalize(fixture(302, b"Accepted", 80));
        assert_eq!(wrong_score.diagnostics, vec![Diagnostic::IncompatibleScore]);
        assert!(!wrong_score.qualifies_for_public_solve(true));

        let mut row = fixture(302, b"Accepted", 100);
        row.contest_id = Some(201);
        let contest = normalize(row);
        assert_eq!(contest.diagnostics, vec![Diagnostic::ConflictingContext]);
        assert!(!contest.qualifies_for_public_solve(true));
    }
}
