//! Class-scoped aggregation and optional model-generated classroom insights.
//!
//! Callers select and authorize one class and assignment before aggregation.
//! Inputs are assigned problems and observed attempts. Learner counts use
//! judged learners. Persisted assignment analysis also provides enrollment totals.
//! Providers receive exact aggregate counts, including small-cohort counts.
//! Callers decide whether sending those counts to a configured provider is allowed.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub(crate) mod openai;
pub use openai::OpenAiProvider;

#[derive(Debug, Clone, Deserialize)]
pub struct ClassroomProblem {
    pub problem_id: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClassroomAttempt {
    pub learner_id: String,
    pub problem_id: String,
    pub passed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub problem_count: usize,
    pub attempt_count: usize,
    pub learner_count: usize,
    pub learner_problem_count: usize,
    pub passed_learner_problem_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagEvidence {
    evidence_id: String,
    pub tag: String,
    #[serde(flatten)]
    pub counts: Counts,
}

impl TagEvidence {
    pub fn evidence_id(&self) -> &str {
        &self.evidence_id
    }
}

/// Roster totals include submissions still pending or ending in a system error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EnrollmentCounts {
    pub enrolled: usize,
    pub submitted: usize,
    pub unsubmitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassroomAggregate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enrollment: Option<EnrollmentCounts>,
    #[serde(flatten)]
    pub counts: Counts,
    pub tags: Vec<TagEvidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggregateError {
    InvalidIdentifier,
    DuplicateProblem,
    UnknownProblem,
    EmptyTag,
}

impl fmt::Display for AggregateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidIdentifier => "Learner and problem identifiers must be nonempty",
            Self::DuplicateProblem => "Problem identifiers must be unique within an assignment",
            Self::UnknownProblem => "Attempts must reference assigned problems",
            Self::EmptyTag => "Tag identifiers must be nonempty",
        })
    }
}

impl std::error::Error for AggregateError {}

#[derive(Default)]
struct Activity<'a> {
    attempt_count: usize,
    learners: BTreeSet<&'a str>,
    outcomes: BTreeMap<(&'a str, &'a str), bool>,
}

impl<'a> Activity<'a> {
    fn observe(&mut self, attempt: &'a ClassroomAttempt) {
        self.attempt_count += 1;
        self.learners.insert(&attempt.learner_id);
        let passed = self
            .outcomes
            .entry((&attempt.learner_id, &attempt.problem_id))
            .or_default();
        *passed |= attempt.passed;
    }

    fn counts(&self, problem_count: usize) -> Counts {
        Counts {
            problem_count,
            attempt_count: self.attempt_count,
            learner_count: self.learners.len(),
            learner_problem_count: self.outcomes.len(),
            passed_learner_problem_count: self.outcomes.values().filter(|&&passed| passed).count(),
        }
    }
}

/// Assigned problems are counted independently of activity. Each learner and
/// problem pair counts as passed if any observed attempt passed.
pub fn aggregate<'a>(
    problems: &'a [ClassroomProblem],
    attempts: &'a [ClassroomAttempt],
) -> Result<ClassroomAggregate, AggregateError> {
    let mut problem_tags = BTreeMap::new();
    let mut tags: BTreeMap<&str, (usize, Activity<'a>)> = BTreeMap::new();
    for problem in problems {
        if problem.problem_id.trim().is_empty() {
            return Err(AggregateError::InvalidIdentifier);
        }
        let unique_tags: BTreeSet<_> = problem.tags.iter().map(String::as_str).collect();
        for &tag in &unique_tags {
            if tag.trim().is_empty() {
                return Err(AggregateError::EmptyTag);
            }
            tags.entry(tag).or_default().0 += 1;
        }
        if problem_tags
            .insert(problem.problem_id.as_str(), unique_tags)
            .is_some()
        {
            return Err(AggregateError::DuplicateProblem);
        }
    }
    let mut activity = Activity::default();
    for attempt in attempts {
        if attempt.learner_id.trim().is_empty() || attempt.problem_id.trim().is_empty() {
            return Err(AggregateError::InvalidIdentifier);
        }
        let assigned_tags = problem_tags
            .get(attempt.problem_id.as_str())
            .ok_or(AggregateError::UnknownProblem)?;
        activity.observe(attempt);
        for tag in assigned_tags {
            tags.get_mut(tag)
                .expect("tag indexed with problem")
                .1
                .observe(attempt);
        }
    }

    Ok(ClassroomAggregate {
        enrollment: None,
        counts: activity.counts(problems.len()),
        tags: tags
            .into_iter()
            .enumerate()
            .map(|(index, (tag, (problem_count, activity)))| TagEvidence {
                evidence_id: format!("tag-{}", index + 1),
                tag: tag.to_owned(),
                counts: activity.counts(problem_count),
            })
            .collect(),
    })
}

/// Each persisted assignment currently selects one problem revision. Every
/// distinct tag therefore has the same counts as the assignment itself.
impl ClassroomAggregate {
    pub(crate) fn for_assignment(
        problem: ClassroomProblem,
        counts: Counts,
        enrollment: EnrollmentCounts,
    ) -> Result<Self, AggregateError> {
        let mut report = aggregate(std::slice::from_ref(&problem), &[])?;
        for evidence in &mut report.tags {
            evidence.counts = counts.clone();
        }
        report.counts = counts;
        report.enrollment = Some(enrollment);
        Ok(report)
    }
}

/// Provider input contains cohort totals and tag evidence with no row identifiers.
/// Unrecognized tag labels are omitted from this input, but remain in the report.
#[derive(Debug, Serialize)]
pub struct InsightInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enrollment: Option<EnrollmentCounts>,
    #[serde(flatten)]
    pub counts: Counts,
    pub tags: Vec<InsightTag>,
}

#[derive(Debug, Serialize)]
pub struct InsightTag {
    evidence_id: String,
    pub tag: &'static str,
    #[serde(flatten)]
    pub counts: Counts,
}

impl InsightTag {
    pub fn evidence_id(&self) -> &str {
        &self.evidence_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Insight {
    pub observation: String,
    pub teaching_action: String,
    pub evidence_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderError {
    InvalidConfiguration,
    Timeout,
    Transport,
    HttpStatus(u16),
    InvalidResponse,
}

impl fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfiguration => formatter.write_str("Invalid model configuration"),
            Self::Timeout => formatter.write_str("Model request timed out"),
            Self::Transport => formatter.write_str("Model request failed"),
            Self::HttpStatus(status) => write!(formatter, "Model service returned HTTP {status}"),
            Self::InvalidResponse => formatter.write_str("Model returned invalid insight data"),
        }
    }
}

impl std::error::Error for ProviderError {}

pub trait InsightProvider {
    fn insights(&self, input: &InsightInput) -> Result<Vec<Insight>, ProviderError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InsightResult {
    Disabled,
    NoEvidence,
    Available { insights: Vec<Insight> },
    Failed { error: ProviderError },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassroomAnalysis {
    pub aggregate: ClassroomAggregate,
    pub model: InsightResult,
}

/// Keeps the aggregate available on provider errors. Model text is advisory:
/// evidence validation verifies reference membership, not factual entailment.
pub fn analyze(
    aggregate: ClassroomAggregate,
    provider: Option<&dyn InsightProvider>,
) -> ClassroomAnalysis {
    let model = if let Some(provider) = provider {
        let input = InsightInput {
            enrollment: aggregate.enrollment,
            counts: aggregate.counts.clone(),
            tags: aggregate
                .tags
                .iter()
                .filter_map(|row| {
                    Some(InsightTag {
                        evidence_id: row.evidence_id.clone(),
                        tag: provider_tag(&row.tag)?,
                        counts: row.counts.clone(),
                    })
                })
                .collect(),
        };
        if input.tags.is_empty() {
            InsightResult::NoEvidence
        } else {
            match provider.insights(&input).and_then(|insights| {
                validate_insights(&input, &insights)?;
                Ok(insights)
            }) {
                Ok(insights) => InsightResult::Available { insights },
                Err(error) => InsightResult::Failed { error },
            }
        }
    } else {
        InsightResult::Disabled
    };
    ClassroomAnalysis { aggregate, model }
}

fn provider_tag(tag: &str) -> Option<&'static str> {
    [
        "boundary_condition",
        "complexity",
        "control_flow",
        "data_structures",
        "dynamic_programming",
        "error_handling",
        "graphs",
        "greedy",
        "mathematics",
        "off_by_one",
        "recursion",
        "search",
        "simulation",
        "sorting",
        "strings",
        "type_mismatch",
        "uninitialized_variable",
    ]
    .into_iter()
    .find(|&known| known == tag)
}

fn validate_insights(input: &InsightInput, insights: &[Insight]) -> Result<(), ProviderError> {
    if insights.is_empty() || insights.len() > 5 {
        return Err(ProviderError::InvalidResponse);
    }
    let known: BTreeSet<_> = input
        .tags
        .iter()
        .map(|tag| tag.evidence_id.as_str())
        .collect();
    for insight in insights {
        if insight.observation.trim().is_empty()
            || insight.observation.len() > 600
            || insight.teaching_action.trim().is_empty()
            || insight.teaching_action.len() > 600
            || insight.evidence_ids.is_empty()
            || insight.evidence_ids.len() > 5
        {
            return Err(ProviderError::InvalidResponse);
        }
        let mut seen = BTreeSet::new();
        if insight
            .evidence_ids
            .iter()
            .any(|id| !known.contains(id.as_str()) || !seen.insert(id))
        {
            return Err(ProviderError::InvalidResponse);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(id: &str, tags: &[&str]) -> ClassroomProblem {
        ClassroomProblem {
            problem_id: id.into(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
        }
    }

    fn attempt(learner: &str, problem: &str, passed: bool) -> ClassroomAttempt {
        ClassroomAttempt {
            learner_id: learner.into(),
            problem_id: problem.into(),
            passed,
        }
    }

    #[test]
    fn assignment_distribution_and_observed_activity_have_separate_denominators() {
        let report = aggregate(
            &[
                problem("p1", &["recursion", "recursion"]),
                problem("p2", &["recursion", "complexity"]),
                problem("p3", &[]),
            ],
            &[
                attempt("a", "p1", false),
                attempt("a", "p1", true),
                attempt("b", "p1", false),
                attempt("a", "p3", true),
            ],
        )
        .unwrap();
        assert_eq!(
            report.counts,
            Counts {
                problem_count: 3,
                attempt_count: 4,
                learner_count: 2,
                learner_problem_count: 3,
                passed_learner_problem_count: 2,
            }
        );
        assert_eq!(
            report.tags[0].counts,
            Counts {
                problem_count: 1,
                ..Counts::default()
            }
        );
        assert_eq!(
            report.tags[1].counts,
            Counts {
                problem_count: 2,
                attempt_count: 3,
                learner_count: 2,
                learner_problem_count: 2,
                passed_learner_problem_count: 1,
            }
        );
        assert_eq!(
            aggregate(&[], &[attempt("a", "other-class-problem", true)]),
            Err(AggregateError::UnknownProblem)
        );
    }

    struct UnlinkedProvider;

    impl InsightProvider for UnlinkedProvider {
        fn insights(&self, _: &InsightInput) -> Result<Vec<Insight>, ProviderError> {
            Ok(vec![Insight {
                observation: "An observation".into(),
                teaching_action: "An action".into(),
                evidence_ids: vec!["tag-100".into()],
            }])
        }
    }

    #[test]
    fn keeps_aggregate_when_provider_returns_unlinked_insight() {
        let report = aggregate(&[problem("p1", &["recursion"])], &[]).unwrap();
        let analysis = analyze(report.clone(), Some(&UnlinkedProvider));
        assert_eq!(analysis.aggregate, report);
        assert_eq!(
            analysis.model,
            InsightResult::Failed {
                error: ProviderError::InvalidResponse
            }
        );
    }

    #[test]
    fn openai_request_contains_aggregate_and_only_controlled_tags() {
        use serde_json::{json, Value};
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::{SocketAddr, TcpListener};
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address: SocketAddr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            let payload: Value =
                serde_json::from_str(request["messages"][1]["content"].as_str().unwrap()).unwrap();
            assert_eq!(payload["problem_count"], 2);
            assert_eq!(payload["tags"].as_array().unwrap().len(), 2);
            assert_eq!(payload["tags"][0]["tag"], "dynamic_programming");
            assert_eq!(payload["tags"][0]["learner_count"], 1);
            assert_eq!(payload["tags"][1]["tag"], "graphs");
            assert_eq!(payload["tags"][1]["problem_count"], 1);
            assert_eq!(payload["tags"][1]["attempt_count"], 0);
            assert_eq!(payload["tags"][1]["learner_count"], 0);
            let body = String::from_utf8(body).unwrap();
            for private_value in ["private-learner", "private-problem", "private-label"] {
                assert!(!body.contains(private_value));
            }
            let insight = json!({
                "insights": [{
                    "observation": "One dynamic programming problem was assigned.",
                    "teaching_action": "Review the recurrence and its base case.",
                    "evidence_ids": [payload["tags"][0]["evidence_id"]]
                }]
            });
            let response = json!({
                "choices": [{"finish_reason": "stop", "message": {"content": insight.to_string()}}]
            })
            .to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
        });
        let provider = OpenAiProvider::new(
            &format!("http://{address}/v1/chat/completions"),
            "fixture",
            None,
            Duration::from_secs(3),
        )
        .unwrap();
        let report = aggregate(
            &[
                problem("private-problem", &["dynamic_programming", "private-label"]),
                problem("untouched-problem", &["graphs"]),
            ],
            &[attempt("private-learner", "private-problem", true)],
        )
        .unwrap();
        let analysis = analyze(report, Some(&provider));
        server.join().unwrap();
        assert!(matches!(analysis.model, InsightResult::Available { .. }));
    }
}
