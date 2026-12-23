use serde::Serialize;

use super::{Principal, Result, Store};
use crate::identity::Role;
use crate::similarity::{
    compare_problems, Language as SimLanguage, ReferenceSolution, SimilarityStatus,
};

const MAX_SCAN_STUDENTS: i64 = 60;
const MAX_REPORT_PAIRS: usize = 50;
const MAX_EXCERPT_CHARS: usize = 1200;

pub enum PlagiarismScope {
    Assignment {
        class_id: String,
        assignment_id: String,
    },
    Contest {
        contest_id: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct PlagiarismPair {
    pub left_learner: String,
    pub left_submission_id: String,
    pub right_learner: String,
    pub right_submission_id: String,
    pub language: String,
    pub status: SimilarityStatus,
    pub ordered_coverage: f64,
    pub linked_coverage: f64,
    pub shared_fragments: usize,
    pub linked_fragments: usize,
    pub left_excerpt: String,
    pub right_excerpt: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlagiarismScanReport {
    pub problem_id: String,
    pub submissions_scanned: usize,
    pub pairs_compared: usize,
    pub pairs: Vec<PlagiarismPair>,
}

struct StudentSnap {
    learner_id: String,
    submission_id: String,
    language: SimLanguage,
    lang_str: String,
    source: String,
}

fn truncate_excerpt(s: &str) -> String {
    let mut out: String = s.chars().take(MAX_EXCERPT_CHARS).collect();
    if s.chars().count() > MAX_EXCERPT_CHARS {
        out.push_str("\n...");
    }
    out
}

impl Store {
    /// Pairwise Tree-sitter AST plagiarism scan across students in a teacher's assignment or contest.
    pub fn scan_student_plagiarism(
        &mut self,
        teacher: &Principal,
        scope: &PlagiarismScope,
        problem_id: &str,
        min_coverage: f64,
    ) -> Result<Option<PlagiarismScanReport>> {
        if teacher.role() != Role::Teacher {
            return Ok(None);
        }
        let problem_id = problem_id.trim();
        if problem_id.is_empty() || problem_id.len() > 256 || problem_id.contains('\0') {
            return Ok(None);
        }
        let min_cov = min_coverage.clamp(0.0, 1.0);

        let rows = match scope {
            PlagiarismScope::Assignment {
                class_id,
                assignment_id,
            } => {
                if class_id.contains('\0') || assignment_id.contains('\0') {
                    return Ok(None);
                }
                let authorized = self
                    .client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_assignments
                         WHERE class_id = $1 AND assignment_id = $2 AND $3 = ANY(teachers)",
                        &[class_id, assignment_id, &teacher.id()],
                    )?
                    .is_some();
                if !authorized {
                    return Ok(None);
                }
                self.client.query(
                    "SELECT DISTINCT ON (s.learner_id)
                            s.learner_id, s.id, s.language, s.source
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.class_id = $1 AND s.assignment_id = $2 AND s.problem_id = $3
                       AND s.language IN ('python3', 'cpp')
                     ORDER BY s.learner_id, (t.result = '\"accepted\"'::jsonb) DESC, s.received_at DESC, s.id DESC
                     LIMIT $4",
                    &[class_id, assignment_id, &problem_id, &MAX_SCAN_STUDENTS],
                )?
            }
            PlagiarismScope::Contest { contest_id } => {
                if contest_id.contains('\0') {
                    return Ok(None);
                }
                let authorized = self
                    .client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_contests
                         WHERE contest_id = $1 AND organizer_id = $2",
                        &[contest_id, &teacher.id()],
                    )?
                    .is_some();
                if !authorized {
                    return Ok(None);
                }
                self.client.query(
                    "SELECT DISTINCT ON (s.learner_id)
                            s.learner_id, s.id, s.language, s.source
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.contest_id = $1 AND s.contest_official AND s.problem_id = $2
                       AND s.language IN ('python3', 'cpp')
                     ORDER BY s.learner_id, (t.result = '\"accepted\"'::jsonb) DESC, s.received_at DESC, s.id DESC
                     LIMIT $3",
                    &[contest_id, &problem_id, &MAX_SCAN_STUDENTS],
                )?
            }
        };

        let mut snaps = Vec::with_capacity(rows.len());
        for r in rows {
            let lang_str: String = r.get(2);
            let Some(language) = (match lang_str.as_str() {
                "python3" => Some(SimLanguage::Python),
                "cpp" => Some(SimLanguage::Cpp),
                _ => None,
            }) else {
                continue;
            };
            let raw_src: Vec<u8> = r.get(3);
            let Ok(source) = String::from_utf8(raw_src) else {
                continue;
            };
            snaps.push(StudentSnap {
                learner_id: r.get(0),
                submission_id: r.get(1),
                language,
                lang_str,
                source,
            });
        }

        let submissions_scanned = snaps.len();
        let mut pairs_compared = 0usize;
        let mut pairs = Vec::new();

        for i in 0..snaps.len() {
            for j in (i + 1)..snaps.len() {
                if snaps[i].language != snaps[j].language {
                    continue;
                }
                pairs_compared += 1;
                let left = [ReferenceSolution {
                    language: snaps[i].language,
                    source: &snaps[i].source,
                }];
                let right = [ReferenceSolution {
                    language: snaps[j].language,
                    source: &snaps[j].source,
                }];
                let report = compare_problems(&left, &right);
                if let Some(ev) = report.best_match {
                    if ev.ordered_coverage >= min_cov {
                        pairs.push(PlagiarismPair {
                            left_learner: snaps[i].learner_id.clone(),
                            left_submission_id: snaps[i].submission_id.clone(),
                            right_learner: snaps[j].learner_id.clone(),
                            right_submission_id: snaps[j].submission_id.clone(),
                            language: snaps[i].lang_str.clone(),
                            status: report.status,
                            ordered_coverage: (ev.ordered_coverage * 1000.0).round() / 1000.0,
                            linked_coverage: (ev.linked_coverage * 1000.0).round() / 1000.0,
                            shared_fragments: ev.distinct_shared_fragments,
                            linked_fragments: ev.distinct_linked_fragments,
                            left_excerpt: truncate_excerpt(&snaps[i].source),
                            right_excerpt: truncate_excerpt(&snaps[j].source),
                        });
                    }
                }
            }
        }

        pairs.sort_by(|a, b| {
            b.ordered_coverage
                .total_cmp(&a.ordered_coverage)
                .then_with(|| b.linked_coverage.total_cmp(&a.linked_coverage))
                .then_with(|| a.left_learner.cmp(&b.left_learner))
        });
        pairs.truncate(MAX_REPORT_PAIRS);

        Ok(Some(PlagiarismScanReport {
            problem_id: problem_id.to_owned(),
            submissions_scanned,
            pairs_compared,
            pairs,
        }))
    }
}
