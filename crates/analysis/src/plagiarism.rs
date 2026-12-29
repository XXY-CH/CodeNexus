use std::cell::OnceCell;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use std::time::Instant;

use crate::similarity::{compare_profiles, Language as SimLanguage, Profile, SimilarityStatus};

const BLOCK_SIZE: usize = 60;
pub const MAX_SCAN_STUDENTS: i64 = 4 * BLOCK_SIZE as i64;
const MAX_REPORT_PAIRS: usize = 50;
const MAX_EXCERPT_CHARS: usize = 1200;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlagiarismScanReport {
    pub problem_id: String,
    pub submissions_scanned: usize,
    pub total_students: usize,
    pub truncated: bool,
    pub pairs_compared: usize,
    pub pairs_matched: usize,
    pub pairs_truncated: bool,
    pub pairs: Vec<PlagiarismPair>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudentPlagiarismSnapshot {
    pub learner_id: String,
    pub submission_id: String,
    pub lang_str: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlagiarismSnapshotSet {
    pub problem_id: String,
    pub total_students: usize,
    pub truncated: bool,
    #[serde(
        serialize_with = "serialize_blocks",
        deserialize_with = "deserialize_blocks"
    )]
    pub snapshots: Vec<StudentPlagiarismSnapshot>,
}

// Keep the original flat wire format for a single block.
fn serialize_blocks<S: serde::Serializer>(
    snapshots: &[StudentPlagiarismSnapshot],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if snapshots.len() <= BLOCK_SIZE {
        return snapshots.serialize(serializer);
    }
    serializer.collect_seq(snapshots.chunks(BLOCK_SIZE))
}

fn deserialize_blocks<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<StudentPlagiarismSnapshot>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Input {
        Flat(Vec<StudentPlagiarismSnapshot>),
        Blocks(Vec<Vec<StudentPlagiarismSnapshot>>),
    }
    match Input::deserialize(deserializer)? {
        Input::Flat(rows) if rows.len() <= BLOCK_SIZE => Ok(rows),
        Input::Blocks(blocks)
            if blocks.len() <= MAX_SCAN_STUDENTS as usize / BLOCK_SIZE
                && blocks.iter().all(|b| (1..=BLOCK_SIZE).contains(&b.len())) =>
        {
            Ok(blocks.into_iter().flatten().collect())
        }
        _ => Err(serde::de::Error::custom("invalid snapshot block size")),
    }
}

impl PlagiarismSnapshotSet {
    pub fn valid_for_analysis(&self) -> bool {
        fn valid_id(id: &str) -> bool {
            id.len() <= 256 && !id.trim().is_empty() && !id.chars().any(char::is_control)
        }
        let mut learners = HashSet::new();
        let mut submissions = HashSet::new();
        valid_id(&self.problem_id)
            && self.snapshots.len() <= MAX_SCAN_STUDENTS as usize
            && self.snapshots.len() <= self.total_students
            && self.truncated == (self.snapshots.len() < self.total_students)
            && self.snapshots.iter().all(|s| {
                valid_id(&s.learner_id)
                    && valid_id(&s.submission_id)
                    && learners.insert(&s.learner_id)
                    && submissions.insert(&s.submission_id)
                    && matches!(
                        s.lang_str.as_str(),
                        "python3" | "cpp" | "java" | "rust" | "go"
                    )
                    && s.source.len() <= codenexus_contracts::MAX_SOURCE_BYTES
            })
    }

    pub fn matches_report(&self, report: &PlagiarismScanReport) -> bool {
        let snaps = &self.snapshots;
        let expected_pairs: usize = snaps
            .iter()
            .enumerate()
            .map(|(i, left)| {
                snaps[i + 1..]
                    .iter()
                    .filter(|right| left.lang_str == right.lang_str)
                    .count()
            })
            .sum();
        let mut seen = HashSet::new();
        report.problem_id == self.problem_id
            && report.submissions_scanned == snaps.len()
            && report.total_students == self.total_students
            && report.truncated == self.truncated
            && report.pairs_compared == expected_pairs
            && report.pairs_matched <= expected_pairs
            && report.pairs.len() == MAX_REPORT_PAIRS.min(report.pairs_matched)
            && report.pairs_truncated == (report.pairs_matched > MAX_REPORT_PAIRS)
            && report.pairs.iter().all(|pair| {
                let index = |learner: &str, id: &str, excerpt: &str| {
                    snaps.iter().position(|s| {
                        s.learner_id == learner
                            && s.submission_id == id
                            && s.lang_str == pair.language
                            && truncate_excerpt(&s.source) == excerpt
                    })
                };
                let left = index(
                    &pair.left_learner,
                    &pair.left_submission_id,
                    &pair.left_excerpt,
                );
                let right = index(
                    &pair.right_learner,
                    &pair.right_submission_id,
                    &pair.right_excerpt,
                );
                matches!((left,right), (Some(i),Some(j)) if i < j && seen.insert((i,j)))
                    && (0.0..=1.0).contains(&pair.ordered_coverage)
                    && (0.0..=1.0).contains(&pair.linked_coverage)
            })
    }

    pub fn compute_until(
        self,
        min_coverage: f64,
        deadline: Instant,
    ) -> Option<PlagiarismScanReport> {
        compute_report(self, min_coverage, Some(deadline))
    }
}

fn truncate_excerpt(s: &str) -> String {
    let mut out: String = s.chars().take(MAX_EXCERPT_CHARS).collect();
    if s.len() > out.len() {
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

pub fn compare_token_shingles(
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
    compute_report(set, min_coverage, None).expect("unlimited scan")
}

fn compute_report(
    set: PlagiarismSnapshotSet,
    min_coverage: f64,
    deadline: Option<Instant>,
) -> Option<PlagiarismScanReport> {
    let min_cov = if min_coverage.is_finite() {
        min_coverage.clamp(0.0, 1.0)
    } else {
        0.35
    };
    let snaps = set.snapshots;
    let submissions_scanned = snaps.len();
    let mut pairs_compared = 0;
    let mut pairs_matched = 0;
    let mut best: Vec<(usize, usize, PlagiarismPair)> = Vec::new();
    // Visit the upper triangle of block pairs with at most 60 live AST profiles.
    let width = if submissions_scanned <= BLOCK_SIZE {
        BLOCK_SIZE
    } else {
        BLOCK_SIZE / 2
    };
    let mut profiles: Vec<_> = (0..submissions_scanned).map(|_| OnceCell::new()).collect();
    for a in (0..submissions_scanned).step_by(width) {
        for b in (a..submissions_scanned).step_by(width) {
            let end = (b + width).min(submissions_scanned);
            let profile_at = |index: usize, language| {
                profiles[index]
                    .get_or_init(|| Profile::from_source(language, &snaps[index].source))
                    .as_ref()
            };
            for i in a..(a + width).min(submissions_scanned) {
                for j in b.max(i + 1)..end {
                    if deadline.is_some_and(|end| Instant::now() >= end) {
                        return None;
                    }
                    let (left, right) = (&snaps[i], &snaps[j]);
                    if left.lang_str != right.lang_str {
                        continue;
                    }
                    pairs_compared += 1;
                    let ast_lang = match left.lang_str.as_str() {
                        "python3" => Some(SimLanguage::Python),
                        "cpp" => Some(SimLanguage::Cpp),
                        _ => None,
                    };
                    let (status, ordered, linked, shared, linked_fragments) =
                        if let Some(language) = ast_lang {
                            let (Some(l), Some(r)) =
                                (profile_at(i, language), profile_at(j, language))
                            else {
                                continue;
                            };
                            let (status, ev) = compare_profiles(l, r, i, j);
                            (
                                status,
                                ev.ordered_coverage,
                                ev.linked_coverage,
                                ev.distinct_shared_fragments,
                                ev.distinct_linked_fragments,
                            )
                        } else if let Some((status, cov, shared)) =
                            compare_token_shingles(&left.source, &right.source)
                        {
                            (status, cov, cov, shared, shared)
                        } else {
                            continue;
                        };
                    if ordered < min_cov {
                        continue;
                    }
                    pairs_matched += 1;
                    let round = |score: f64| (score * 1000.0).round() / 1000.0;
                    let ordered = round(ordered);
                    let linked = round(linked);
                    let pos = best.partition_point(|(_, previous_j, pair)| {
                        ordered
                            .total_cmp(&pair.ordered_coverage)
                            .then_with(|| linked.total_cmp(&pair.linked_coverage))
                            .then_with(|| pair.left_learner.cmp(&left.learner_id))
                            .then_with(|| previous_j.cmp(&j))
                            .is_lt()
                    });
                    if pos >= MAX_REPORT_PAIRS {
                        continue;
                    }
                    best.insert(
                        pos,
                        (
                            i,
                            j,
                            PlagiarismPair {
                                left_learner: left.learner_id.clone(),
                                left_submission_id: left.submission_id.clone(),
                                right_learner: right.learner_id.clone(),
                                right_submission_id: right.submission_id.clone(),
                                language: left.lang_str.clone(),
                                status,
                                ordered_coverage: ordered,
                                linked_coverage: linked,
                                shared_fragments: shared,
                                linked_fragments,
                                left_excerpt: String::new(),
                                right_excerpt: String::new(),
                            },
                        ),
                    );
                    best.truncate(MAX_REPORT_PAIRS);
                }
            }
            if b != a {
                profiles[b..end].fill_with(OnceCell::new);
            }
        }
        profiles[a..(a + width).min(submissions_scanned)].fill_with(OnceCell::new);
    }
    let pairs = best
        .into_iter()
        .map(|(i, j, mut pair)| {
            pair.left_excerpt = truncate_excerpt(&snaps[i].source);
            pair.right_excerpt = truncate_excerpt(&snaps[j].source);
            pair
        })
        .collect();
    Some(PlagiarismScanReport {
        problem_id: set.problem_id,
        submissions_scanned,
        total_students: set.total_students,
        truncated: set.truncated,
        pairs_compared,
        pairs_matched,
        pairs_truncated: pairs_matched > MAX_REPORT_PAIRS,
        pairs,
    })
}
