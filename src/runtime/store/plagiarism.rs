use std::collections::HashSet;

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
    pub total_students: usize,
    pub truncated: bool,
    pub pairs_compared: usize,
    pub pairs: Vec<PlagiarismPair>,
}

#[derive(Debug, Clone)]
pub struct StudentPlagiarismSnapshot {
    learner_id: String,
    submission_id: String,
    lang_str: String,
    source: String,
}

#[derive(Debug, Clone)]
pub struct PlagiarismSnapshotSet {
    pub problem_id: String,
    pub total_students: usize,
    pub truncated: bool,
    pub snapshots: Vec<StudentPlagiarismSnapshot>,
}

fn truncate_excerpt(s: &str) -> String {
    let mut out: String = s.chars().take(MAX_EXCERPT_CHARS).collect();
    if s.chars().count() > MAX_EXCERPT_CHARS {
        out.push_str("\n...");
    }
    out
}

/// Normalize Java/Rust/Go source into canonical structural tokens (stripping comments and
/// collapsing user identifiers/literals to placeholders) for 5-gram structural comparison.
fn tokenize_c_family_structure(src: &str) -> Vec<String> {
    const KEYWORDS: &[&str] = &[
        "if",
        "else",
        "for",
        "while",
        "loop",
        "match",
        "switch",
        "case",
        "default",
        "break",
        "continue",
        "return",
        "func",
        "fn",
        "def",
        "class",
        "struct",
        "enum",
        "trait",
        "impl",
        "interface",
        "package",
        "import",
        "use",
        "pub",
        "public",
        "private",
        "protected",
        "static",
        "final",
        "const",
        "let",
        "mut",
        "var",
        "void",
        "int",
        "long",
        "short",
        "byte",
        "bool",
        "boolean",
        "char",
        "float",
        "double",
        "string",
        "String",
        "new",
        "try",
        "catch",
        "finally",
        "throw",
        "defer",
        "go",
        "range",
        "select",
        "chan",
        "map",
        "true",
        "false",
        "null",
        "nil",
        "self",
        "this",
        "super",
        "in",
        "as",
        "where",
        "type",
    ];
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        // String/char literal
        if b == b'"' || b == b'\'' || b == b'`' {
            let quote = b;
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' && quote != b'`' && i + 1 < bytes.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            i = (i + 1).min(bytes.len());
            tokens.push("STR".to_owned());
            continue;
        }
        // Number literal
        if b.is_ascii_digit() {
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            tokens.push("NUM".to_owned());
            continue;
        }
        // Identifier or keyword
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &src[start..i];
            if KEYWORDS.contains(&word) {
                tokens.push(word.to_owned());
            } else {
                tokens.push("ID".to_owned());
            }
            continue;
        }
        // Operators / punctuation (merge 2-char operators like ==, !=, <=, >=, +=, ->, ::)
        if i + 1 < bytes.len()
            && matches!(
                (b, bytes[i + 1]),
                (b'=', b'=')
                    | (b'!', b'=')
                    | (b'<', b'=')
                    | (b'>', b'=')
                    | (b'+', b'=')
                    | (b'-', b'=')
                    | (b'*', b'=')
                    | (b'/', b'=')
                    | (b'&', b'&')
                    | (b'|', b'|')
                    | (b':', b'=')
                    | (b':', b':')
                    | (b'-', b'>')
                    | (b'+', b'+')
                    | (b'-', b'-')
            )
        {
            tokens.push(src[i..i + 2].to_owned());
            i += 2;
            continue;
        }
        tokens.push((b as char).to_string());
        i += 1;
    }
    tokens
}

pub(super) fn compare_token_shingles(
    left_src: &str,
    right_src: &str,
) -> Option<(SimilarityStatus, f64, usize)> {
    const K: usize = 5;
    let lt = tokenize_c_family_structure(left_src);
    let rt = tokenize_c_family_structure(right_src);
    if lt.len() < K || rt.len() < K {
        return None;
    }
    let lset: HashSet<String> = lt.windows(K).map(|w| w.join(" ")).collect();
    let rset: HashSet<String> = rt.windows(K).map(|w| w.join(" ")).collect();
    if lset.is_empty() || rset.is_empty() {
        return None;
    }
    let shared = lset.intersection(&rset).count();
    let dice = (2.0 * shared as f64) / ((lset.len() + rset.len()) as f64);
    let status = if dice >= 0.75 && shared >= 6 {
        SimilarityStatus::StructuralCandidate
    } else {
        SimilarityStatus::WeakEvidence
    };
    Some((status, dice, shared))
}

/// Pure-CPU pairwise comparison (run inside `spawn_blocking`, never on a DB worker thread).
pub fn compute_plagiarism_report(
    set: PlagiarismSnapshotSet,
    min_coverage: f64,
) -> PlagiarismScanReport {
    let min_cov = if min_coverage.is_finite() {
        min_coverage.clamp(0.0, 1.0)
    } else {
        0.35
    };
    let snaps = set.snapshots;
    let submissions_scanned = snaps.len();
    let mut pairs_compared = 0usize;
    let mut pairs = Vec::new();

    for i in 0..snaps.len() {
        for j in (i + 1)..snaps.len() {
            if snaps[i].lang_str != snaps[j].lang_str {
                continue;
            }
            pairs_compared += 1;
            let ast_lang = match snaps[i].lang_str.as_str() {
                "python3" => Some(SimLanguage::Python),
                "cpp" => Some(SimLanguage::Cpp),
                _ => None,
            };
            if let Some(language) = ast_lang {
                let left = [ReferenceSolution {
                    language,
                    source: &snaps[i].source,
                }];
                let right = [ReferenceSolution {
                    language,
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
            } else if let Some((status, cov, shared)) =
                compare_token_shingles(&snaps[i].source, &snaps[j].source)
            {
                if cov >= min_cov {
                    let rounded = (cov * 1000.0).round() / 1000.0;
                    pairs.push(PlagiarismPair {
                        left_learner: snaps[i].learner_id.clone(),
                        left_submission_id: snaps[i].submission_id.clone(),
                        right_learner: snaps[j].learner_id.clone(),
                        right_submission_id: snaps[j].submission_id.clone(),
                        language: snaps[i].lang_str.clone(),
                        status,
                        ordered_coverage: rounded,
                        linked_coverage: rounded,
                        shared_fragments: shared,
                        linked_fragments: shared,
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

    PlagiarismScanReport {
        problem_id: set.problem_id,
        submissions_scanned,
        total_students: set.total_students,
        truncated: set.truncated,
        pairs_compared,
        pairs,
    }
}

impl Store {
    /// Load per-student code snapshots for plagiarism scanning across all 5 languages.
    /// Separates fast DB reads from CPU-heavy AST/shingle comparison.
    pub fn load_plagiarism_snapshots(
        &mut self,
        teacher: &Principal,
        scope: &PlagiarismScope,
        problem_id: &str,
    ) -> Result<Option<PlagiarismSnapshotSet>> {
        if teacher.role() != Role::Teacher {
            return Ok(None);
        }
        let problem_id = problem_id.trim();
        if problem_id.is_empty() || problem_id.len() > 256 || problem_id.contains('\0') {
            return Ok(None);
        }
        let fetch_limit = MAX_SCAN_STUDENTS + 1;

        let (rows, total_students): (Vec<_>, i64) = match scope {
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
                let total: i64 = self
                    .client
                    .query_one(
                        "SELECT count(DISTINCT s.learner_id)
                         FROM public.codenexus_v2_submissions s
                         JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                         WHERE s.class_id = $1 AND s.assignment_id = $2 AND s.problem_id = $3
                           AND s.language IN ('python3', 'cpp', 'java', 'rust', 'go')",
                        &[class_id, assignment_id, &problem_id],
                    )?
                    .get(0);
                let rows = self.client.query(
                    "SELECT DISTINCT ON (s.learner_id)
                            s.learner_id, s.id, s.language, s.source
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.class_id = $1 AND s.assignment_id = $2 AND s.problem_id = $3
                       AND s.language IN ('python3', 'cpp', 'java', 'rust', 'go')
                     ORDER BY s.learner_id, (t.result = '\"accepted\"'::jsonb) DESC, s.received_at DESC, s.id DESC
                     LIMIT $4",
                    &[class_id, assignment_id, &problem_id, &fetch_limit],
                )?;
                (rows, total)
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
                let total: i64 = self
                    .client
                    .query_one(
                        "SELECT count(DISTINCT s.learner_id)
                         FROM public.codenexus_v2_submissions s
                         JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                         WHERE s.contest_id = $1 AND s.contest_official AND s.problem_id = $2
                           AND s.language IN ('python3', 'cpp', 'java', 'rust', 'go')",
                        &[contest_id, &problem_id],
                    )?
                    .get(0);
                let rows = self.client.query(
                    "SELECT DISTINCT ON (s.learner_id)
                            s.learner_id, s.id, s.language, s.source
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.contest_id = $1 AND s.contest_official AND s.problem_id = $2
                       AND s.language IN ('python3', 'cpp', 'java', 'rust', 'go')
                     ORDER BY s.learner_id, (t.result = '\"accepted\"'::jsonb) DESC, s.received_at DESC, s.id DESC
                     LIMIT $3",
                    &[contest_id, &problem_id, &fetch_limit],
                )?;
                (rows, total)
            }
        };

        let truncated = rows.len() > MAX_SCAN_STUDENTS as usize;
        let mut snapshots = Vec::with_capacity(rows.len().min(MAX_SCAN_STUDENTS as usize));
        for r in rows.into_iter().take(MAX_SCAN_STUDENTS as usize) {
            let lang_str: String = r.get(2);
            let raw_src: Vec<u8> = r.get(3);
            let Ok(source) = String::from_utf8(raw_src) else {
                continue;
            };
            snapshots.push(StudentPlagiarismSnapshot {
                learner_id: r.get(0),
                submission_id: r.get(1),
                lang_str,
                source,
            });
        }

        Ok(Some(PlagiarismSnapshotSet {
            problem_id: problem_id.to_owned(),
            total_students: total_students.max(snapshots.len() as i64) as usize,
            truncated,
            snapshots,
        }))
    }

    /// Pairwise plagiarism scan across students in a teacher's assignment or contest.
    pub fn scan_student_plagiarism(
        &mut self,
        teacher: &Principal,
        scope: &PlagiarismScope,
        problem_id: &str,
        min_coverage: f64,
    ) -> Result<Option<PlagiarismScanReport>> {
        let Some(set) = self.load_plagiarism_snapshots(teacher, scope, problem_id)? else {
            return Ok(None);
        };
        Ok(Some(compute_plagiarism_report(set, min_coverage)))
    }
}
