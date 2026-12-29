use std::{
    env,
    time::{Duration, Instant},
};

use crate::plagiarism::{compute_plagiarism_report, PlagiarismScanReport, PlagiarismSnapshotSet};
use crate::similarity::{
    compare_until, Language, ProblemSimilarity, ReferenceSolution, ReferenceStatus,
    SimilarityStatus,
};
use serde::{Deserialize, Serialize};

pub const PATH: &str = "/internal/v1/plagiarism/scan";
// Allow six-byte JSON escapes for each byte of 60 x 64 KiB submissions.
pub const MAX_BODY: usize = 24 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scan {
    pub set: PlagiarismSnapshotSet,
    pub min_coverage: f64,
}

pub trait Job: Serialize + serde::de::DeserializeOwned + Send + 'static {
    type Output: Serialize + serde::de::DeserializeOwned + Send + 'static;
    const PATH: &'static str;
    const BODY_LIMIT: usize;
    fn valid(&self) -> bool;
    fn compute(self, deadline: Option<Instant>) -> Option<Self::Output>;
    fn matches_report(&self, report: &Self::Output) -> bool;
}

impl Job for Scan {
    type Output = PlagiarismScanReport;
    const PATH: &'static str = PATH;
    const BODY_LIMIT: usize = MAX_BODY;

    fn valid(&self) -> bool {
        self.set.valid_for_analysis() && (0.0..=1.0).contains(&self.min_coverage)
    }

    fn compute(self, deadline: Option<Instant>) -> Option<Self::Output> {
        match deadline {
            Some(end) => self.set.compute_until(self.min_coverage, end),
            None => Some(compute_plagiarism_report(self.set, self.min_coverage)),
        }
    }

    fn matches_report(&self, report: &Self::Output) -> bool {
        self.set.matches_report(report)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub language: Language,
    pub source: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub left: Vec<Reference>,
    pub right: Vec<Reference>,
}

const MAX_REFERENCES: usize = 4;
const MAX_REFERENCE_BYTES: usize = 64 * 1024;

impl Job for Comparison {
    type Output = ProblemSimilarity;
    const PATH: &'static str = "/internal/v1/problems/similarity";
    const BODY_LIMIT: usize = 2 * (MAX_REFERENCES * MAX_REFERENCE_BYTES * 6 + 4096);

    fn valid(&self) -> bool {
        [&self.left, &self.right].into_iter().all(|side| {
            side.len() <= MAX_REFERENCES
                && side.iter().all(|r| {
                    r.source.len() <= MAX_REFERENCE_BYTES
                        && !r.source.contains('\0')
                        && !r.source.trim().is_empty()
                })
        })
    }

    fn compute(self, deadline: Option<Instant>) -> Option<Self::Output> {
        fn borrow(side: &[Reference]) -> Vec<ReferenceSolution<'_>> {
            side.iter()
                .map(|r| ReferenceSolution {
                    language: r.language,
                    source: &r.source,
                })
                .collect()
        }
        compare_until(&borrow(&self.left), &borrow(&self.right), deadline)
    }

    fn matches_report(&self, report: &Self::Output) -> bool {
        if report.left_references.len() != self.left.len()
            || report.right_references.len() != self.right.len()
        {
            return false;
        }
        let comparable = |i: usize, j: usize| {
            report.left_references.get(i) == Some(&ReferenceStatus::Usable)
                && report.right_references.get(j) == Some(&ReferenceStatus::Usable)
                && self.left[i].language == self.right[j].language
        };
        let pairs = (0..self.left.len())
            .map(|i| (0..self.right.len()).filter(|&j| comparable(i, j)).count())
            .sum::<usize>();
        if pairs != report.comparable_pairs {
            return false;
        }
        match &report.best_match {
            None => pairs == 0 && report.status == SimilarityStatus::InsufficientEvidence,
            Some(best) => {
                comparable(best.left_index, best.right_index) && best.valid_for(report.status)
            }
        }
    }
}

pub fn token() -> Result<String, &'static str> {
    env::var("CODENEXUS_ANALYSIS_TOKEN")
        .ok()
        .filter(|s| (32..=256).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or("CODENEXUS_ANALYSIS_TOKEN requires 32 to 256 visible ASCII bytes")
}

pub fn timeout() -> Result<Duration, &'static str> {
    match env::var("CODENEXUS_ANALYSIS_TIMEOUT_MS") {
        Err(env::VarError::NotPresent) => Ok(Duration::from_secs(30)),
        value => value
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|ms| (1..=300_000).contains(ms))
            .map(Duration::from_millis)
            .ok_or("invalid CODENEXUS_ANALYSIS_TIMEOUT_MS"),
    }
}
