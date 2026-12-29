//! Structural candidate retrieval for problems with reference solutions.
//!
//! A candidate warrants review against the problem statements and input/output
//! contracts. Shared implementations can solve different problems, and distinct
//! implementations can solve the same problem.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};
use tree_sitter::{Node, ParseOptions, ParseState, Parser};

const MAX_SOURCE_BYTES: usize = 256 * 1024;
const MAX_AST_NODES: usize = 12_000;
const MAX_AST_DEPTH: usize = 160;
const MAX_FRAGMENT_NODES: usize = 180;
const MAX_FRAGMENTS: usize = 256;
const MIN_DISTINCT_FRAGMENTS: usize = 4;
const MAX_PARSE_TIME: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Language {
    #[serde(rename = "python3")]
    Python,
    #[serde(rename = "cpp")]
    Cpp,
}

#[derive(Clone, Copy, Debug)]
pub struct ReferenceSolution<'a> {
    pub language: Language,
    pub source: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceStatus {
    Usable,
    InsufficientStructure,
    InvalidSyntax,
    LimitExceeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimilarityStatus {
    StructuralCandidate,
    WeakEvidence,
    InsufficientEvidence,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchEvidence {
    pub left_index: usize,
    pub right_index: usize,
    /// Ordered shared fragment coverage, normalized against both references.
    /// This is a structural overlap score and has no probabilistic interpretation.
    pub ordered_coverage: f64,
    /// Ordered coverage that also preserves lexically inferred identifier reuse
    /// across the compared statements.
    pub linked_coverage: f64,
    pub distinct_shared_fragments: usize,
    pub distinct_linked_fragments: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProblemSimilarity {
    pub status: SimilarityStatus,
    pub left_references: Vec<ReferenceStatus>,
    pub right_references: Vec<ReferenceStatus>,
    /// Indices address the arrays supplied to `compare_problems`.
    pub best_match: Option<MatchEvidence>,
    pub comparable_pairs: usize,
}

/// Compare reference approaches across two problems using same-language pairs.
///
/// The best qualifying pair supplies the candidate evidence. Repeated copies
/// of a reference cannot increase the strength of the evidence.
pub fn compare_problems(
    left: &[ReferenceSolution<'_>],
    right: &[ReferenceSolution<'_>],
) -> ProblemSimilarity {
    compare_until(left, right, None).expect("unlimited comparison")
}

pub(crate) fn compare_until(
    left: &[ReferenceSolution<'_>],
    right: &[ReferenceSolution<'_>],
    deadline: Option<Instant>,
) -> Option<ProblemSimilarity> {
    let expired = || deadline.is_some_and(|end| Instant::now() >= end);
    let mut parsers = Parsers::default();
    let mut profiles = |side: &[ReferenceSolution<'_>]| {
        side.iter()
            .map(|r| (!expired()).then(|| profile(r, &mut parsers)))
            .collect::<Option<Vec<_>>>()
    };
    let left_profiles = profiles(left)?;
    let right_profiles = profiles(right)?;
    let mut result = ProblemSimilarity {
        status: SimilarityStatus::InsufficientEvidence,
        left_references: left_profiles.iter().map(|(status, _)| *status).collect(),
        right_references: right_profiles.iter().map(|(status, _)| *status).collect(),
        best_match: None,
        comparable_pairs: 0,
    };

    for (left_index, (_, left_profile)) in left_profiles.iter().enumerate() {
        let Some(left_profile) = left_profile else {
            continue;
        };
        for (right_index, (_, right_profile)) in right_profiles.iter().enumerate() {
            let Some(right_profile) = right_profile else {
                continue;
            };
            if left[left_index].language != right[right_index].language {
                continue;
            }
            if expired() {
                return None;
            }
            result.comparable_pairs += 1;
            let (status, evidence) =
                compare_profiles(left_profile, right_profile, left_index, right_index);
            let replace = match &result.best_match {
                None => true,
                Some(best) if status == result.status => {
                    evidence.linked_coverage > best.linked_coverage
                        || (evidence.linked_coverage == best.linked_coverage
                            && evidence.ordered_coverage > best.ordered_coverage)
                }
                Some(_) => status == SimilarityStatus::StructuralCandidate,
            };
            if replace {
                result.status = status;
                result.best_match = Some(evidence);
            }
        }
    }
    (!expired()).then_some(result)
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Fragment {
    local: u64,
    linked: u64,
}

#[derive(Default)]
struct Parsers {
    python: Option<Parser>,
    cpp: Option<Parser>,
}

impl Parsers {
    fn get(&mut self, language: Language) -> &mut Parser {
        let slot = match language {
            Language::Python => &mut self.python,
            Language::Cpp => &mut self.cpp,
        };
        slot.get_or_insert_with(|| {
            let mut parser = Parser::new();
            let grammar = match language {
                Language::Python => tree_sitter_python::LANGUAGE.into(),
                Language::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            };
            parser
                .set_language(&grammar)
                .expect("bundled grammar uses a supported tree-sitter ABI");
            parser
        })
    }
}

#[derive(Default)]
pub(crate) struct Profile {
    fragments: Vec<Fragment>,
    local_distinct: Vec<u64>,
    linked_distinct: Vec<(u64, u64)>,
    signals: u8,
}

#[cfg(test)]
thread_local! {
    static PROFILE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn profile(
    reference: &ReferenceSolution<'_>,
    parsers: &mut Parsers,
) -> (ReferenceStatus, Option<Profile>) {
    #[cfg(test)]
    PROFILE_CALLS.set(PROFILE_CALLS.get() + 1);
    if reference.source.len() > MAX_SOURCE_BYTES {
        return (ReferenceStatus::LimitExceeded, None);
    }
    let parser = parsers.get(reference.language);
    let start = Instant::now();
    let mut exhausted = |_: &ParseState| start.elapsed() >= MAX_PARSE_TIME;
    let options = ParseOptions::new().progress_callback(&mut exhausted);
    let Some(tree) = parser.parse_with_options(
        &mut |offset, _| reference.source.as_bytes().get(offset..).unwrap_or(&[]),
        None,
        Some(options),
    ) else {
        return (ReferenceStatus::LimitExceeded, None);
    };
    if tree.root_node().has_error() {
        return (ReferenceStatus::InvalidSyntax, None);
    }
    let mut profile = Profile::default();
    let mut symbols = HashMap::new();
    let mut local_scratch = HashMap::new();
    let mut visited = 0;
    if scan(
        tree.root_node(),
        reference.source,
        0,
        &mut visited,
        &mut symbols,
        &mut local_scratch,
        &mut profile,
    )
    .is_none()
    {
        return (ReferenceStatus::LimitExceeded, None);
    }

    let mut seen = HashSet::with_capacity(profile.fragments.len());
    profile.local_distinct.reserve(profile.fragments.len());
    profile.linked_distinct.reserve(profile.fragments.len());
    for fragment in &profile.fragments {
        if seen.insert(fragment.local) {
            profile.local_distinct.push(fragment.local);
            profile
                .linked_distinct
                .push((fragment.local, fragment.linked));
        }
    }
    if profile.local_distinct.len() < MIN_DISTINCT_FRAGMENTS || profile.signals.count_ones() < 2 {
        return (ReferenceStatus::InsufficientStructure, None);
    }
    (ReferenceStatus::Usable, Some(profile))
}

fn scan<'source>(
    node: Node<'_>,
    source: &'source str,
    depth: usize,
    visited: &mut usize,
    symbols: &mut HashMap<&'source str, usize>,
    local_scratch: &mut HashMap<&'source str, usize>,
    profile: &mut Profile,
) -> Option<()> {
    *visited += 1;
    if depth > MAX_AST_DEPTH || *visited > MAX_AST_NODES {
        return None;
    }
    if ignored(node, source) {
        return Some(());
    }
    // Keep unrelated routines from shifting each other's identifier numbers.
    if matches!(node.kind(), "function_definition" | "lambda") {
        let mut routine_symbols = HashMap::new();
        return scan_children(
            node,
            source,
            depth,
            visited,
            &mut routine_symbols,
            local_scratch,
            profile,
        );
    }
    if statement(node) {
        local_scratch.clear();
        let mut fingerprint = Fingerprint::default();
        if fingerprint
            .write(node, None, source, local_scratch, symbols)
            .is_some()
            && fingerprint.signals != 0
        {
            if profile.fragments.len() == MAX_FRAGMENTS {
                return None;
            }
            profile.fragments.push(Fragment {
                local: fingerprint.local.finish(),
                linked: fingerprint.linked.finish(),
            });
            profile.signals |= fingerprint.signals;
        }
    }
    if is_identifier(node) {
        symbol_id(symbols, &source[node.byte_range()]);
    }
    scan_children(
        node,
        source,
        depth,
        visited,
        symbols,
        local_scratch,
        profile,
    )
}

fn scan_children<'source>(
    node: Node<'_>,
    source: &'source str,
    depth: usize,
    visited: &mut usize,
    symbols: &mut HashMap<&'source str, usize>,
    local_scratch: &mut HashMap<&'source str, usize>,
    profile: &mut Profile,
) -> Option<()> {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        scan(
            child,
            source,
            depth + 1,
            visited,
            symbols,
            local_scratch,
            profile,
        )?;
    }
    Some(())
}

fn ignored(node: Node<'_>, source: &str) -> bool {
    if matches!(
        node.kind(),
        "comment"
            | "import_statement"
            | "import_from_statement"
            | "future_import_statement"
            | "using_declaration"
            | "preproc_include"
            | "preproc_def"
            | "preproc_function_def"
    ) {
        return true;
    }
    if node.kind() != "expression_statement" {
        return false;
    }
    let Some(expression) = node.named_child(0) else {
        return false;
    };
    if matches!(expression.kind(), "call" | "call_expression") {
        return expression
            .child_by_field_name("function")
            .is_some_and(|callee| {
                matches!(
                    &source[callee.byte_range()],
                    "print" | "input" | "scanf" | "printf" | "std::scanf" | "std::printf"
                )
            });
    }
    let mut stream = expression;
    while stream.kind() == "binary_expression"
        && stream
            .child_by_field_name("operator")
            .is_some_and(|op| matches!(op.kind(), "<<" | ">>"))
    {
        let Some(left) = stream.child_by_field_name("left") else {
            break;
        };
        stream = left;
    }
    stream != expression
        && matches!(
            &source[stream.byte_range()],
            "cin" | "cout" | "cerr" | "clog" | "std::cin" | "std::cout" | "std::cerr" | "std::clog"
        )
}

fn statement(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "expression_statement"
            | "return_statement"
            | "declaration"
            | "if_statement"
            | "for_statement"
            | "for_range_loop"
            | "while_statement"
            | "do_statement"
            | "switch_statement"
            | "match_statement"
    )
}

fn is_identifier(node: Node<'_>) -> bool {
    node.kind() == "identifier"
}

fn symbol_id<'source>(symbols: &mut HashMap<&'source str, usize>, name: &'source str) -> usize {
    let next = symbols.len();
    *symbols.entry(name).or_insert(next)
}

#[derive(Default)]
struct Fingerprint {
    local: DefaultHasher,
    linked: DefaultHasher,
    nodes: usize,
    signals: u8,
}

impl Fingerprint {
    fn write<'source>(
        &mut self,
        node: Node<'_>,
        field: Option<&str>,
        source: &'source str,
        local_symbols: &mut HashMap<&'source str, usize>,
        linked_symbols: &mut HashMap<&'source str, usize>,
    ) -> Option<()> {
        if ignored(node, source) {
            return Some(());
        }
        self.nodes += 1;
        if self.nodes > MAX_FRAGMENT_NODES {
            return None;
        }
        let kind = node.kind();
        // Parentheses still affect the parsed operators and operand fields.
        if matches!(kind, "parenthesized_expression") && node.named_child_count() == 1 {
            return self.write(
                node.named_child(0)?,
                field,
                source,
                local_symbols,
                linked_symbols,
            );
        }
        self.emit((true, field, kind));
        self.signals |= match kind {
            "if_statement" | "switch_statement" | "match_statement" | "conditional_expression" => 1,
            "for_statement" | "for_range_loop" | "while_statement" | "do_statement" => 2,
            "binary_operator"
            | "binary_expression"
            | "boolean_operator"
            | "comparison_operator"
            | "unary_operator"
            | "unary_expression" => 4,
            "subscript"
            | "subscript_expression"
            | "list_comprehension"
            | "dictionary_comprehension"
            | "set_comprehension" => 8,
            "augmented_assignment" | "update_expression" => 16,
            _ => 0,
        };
        if is_identifier(node) {
            let name = &source[node.byte_range()];
            if matches!(field, Some("attribute" | "field" | "function"))
                || matches!(
                    name,
                    "print" | "input" | "scanf" | "printf" | "cin" | "cout"
                )
            {
                self.emit(name);
            } else {
                symbol_id(local_symbols, name).hash(&mut self.local);
                symbol_id(linked_symbols, name).hash(&mut self.linked);
            }
        } else if node.child_count() == 0
            && matches!(
                kind,
                "integer"
                    | "float"
                    | "number_literal"
                    | "char_literal"
                    | "string_content"
                    | "field_identifier"
                    | "type_identifier"
                    | "namespace_identifier"
                    | "primitive_type"
            )
        {
            self.emit(&source[node.byte_range()]);
        }
        let mut cursor = node.walk();
        for (index, child) in node.children(&mut cursor).enumerate() {
            if child.is_named() || !matches!(child.kind(), "(" | ")" | "," | ";" | "{" | "}") {
                self.write(
                    child,
                    node.field_name_for_child(index as u32),
                    source,
                    local_symbols,
                    linked_symbols,
                )?;
            }
        }
        self.emit(false);
        Some(())
    }

    fn emit(&mut self, value: impl Hash) {
        value.hash(&mut self.local);
        value.hash(&mut self.linked);
    }
}

impl Profile {
    pub(crate) fn from_source(language: Language, source: &str) -> Option<Self> {
        profile(
            &ReferenceSolution { language, source },
            &mut Parsers::default(),
        )
        .1
    }
}

pub(crate) fn compare_profiles(
    left: &Profile,
    right: &Profile,
    left_index: usize,
    right_index: usize,
) -> (SimilarityStatus, MatchEvidence) {
    let distinct_shared_fragments = ordered_overlap(&left.local_distinct, &right.local_distinct);
    let distinct_linked_fragments = ordered_overlap(&left.linked_distinct, &right.linked_distinct);
    let evidence = MatchEvidence {
        left_index,
        right_index,
        ordered_coverage: 2.0 * distinct_shared_fragments as f64
            / (left.local_distinct.len() + right.local_distinct.len()) as f64,
        linked_coverage: 2.0 * distinct_linked_fragments as f64
            / (left.linked_distinct.len() + right.linked_distinct.len()) as f64,
        distinct_shared_fragments,
        distinct_linked_fragments,
    };
    (evidence.status(), evidence)
}

impl MatchEvidence {
    pub(crate) fn valid_for(&self, status: SimilarityStatus) -> bool {
        (0.0..=1.0).contains(&self.ordered_coverage)
            && (0.0..=self.ordered_coverage).contains(&self.linked_coverage)
            && self.distinct_linked_fragments <= self.distinct_shared_fragments
            && self.distinct_shared_fragments <= MAX_FRAGMENTS
            && self.status() == status
    }

    fn status(&self) -> SimilarityStatus {
        if self.ordered_coverage >= 0.75
            && self.linked_coverage >= 0.65
            && self.distinct_shared_fragments >= MIN_DISTINCT_FRAGMENTS
            && self.distinct_linked_fragments >= MIN_DISTINCT_FRAGMENTS
        {
            SimilarityStatus::StructuralCandidate
        } else {
            SimilarityStatus::WeakEvidence
        }
    }
}

#[cfg(test)]
fn distinct_in_order<T: Copy + Eq + Hash>(
    fragments: &[Fragment],
    key: impl Fn(&Fragment) -> T,
) -> Vec<T> {
    let mut seen = HashSet::with_capacity(fragments.len());
    fragments
        .iter()
        .filter(|fragment| seen.insert(fragment.local))
        .map(key)
        .collect()
}

fn ordered_overlap<T: Eq>(mut left: &[T], mut right: &[T]) -> usize {
    let mut matched = 0;
    while let (Some(l), Some(r)) = (left.first(), right.first()) {
        if l != r {
            break;
        }
        matched += 1;
        left = &left[1..];
        right = &right[1..];
    }
    while let (Some(l), Some(r)) = (left.last(), right.last()) {
        if l != r {
            break;
        }
        matched += 1;
        left = &left[..left.len() - 1];
        right = &right[..right.len() - 1];
    }
    if left.is_empty() || right.is_empty() {
        return matched;
    }
    let (outer, inner) = if left.len() >= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    let mut lengths = vec![0; inner.len() + 1];
    for left_item in outer {
        let mut diagonal = 0;
        for (index, right_item) in inner.iter().enumerate() {
            let previous = lengths[index + 1];
            lengths[index + 1] = if left_item == right_item {
                diagonal + 1
            } else {
                previous.max(lengths[index])
            };
            diagonal = previous;
        }
    }
    matched + lengths[inner.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PYTHON: &str = r#"
def score(values):
    total = 0
    largest = 0
    for i in range(len(values)):
        current = values[i] * 2
        if current > largest:
            largest += current
        total += current - largest
    return total + largest
"#;

    const CPP: &str = r#"
int score(int* values, int n) {
    int total = 0, largest = 0;
    for (int i = 0; i < n; ++i) {
        int current = values[i] * 2;
        if (current > largest)
            largest += current;
        total += current - largest;
    }
    return total + largest;
}
"#;

    fn python(source: &str) -> ReferenceSolution<'_> {
        ReferenceSolution {
            language: Language::Python,
            source,
        }
    }

    fn cpp(source: &str) -> ReferenceSolution<'_> {
        ReferenceSolution {
            language: Language::Cpp,
            source,
        }
    }

    #[test]
    fn student_scan_matches_single_reference_pairs_and_profiles_each_snapshot_once() {
        use crate::plagiarism::{
            compute_plagiarism_report, PlagiarismSnapshotSet, StudentPlagiarismSnapshot,
        };

        let changed = PYTHON
            .replace("* 2", "+ 2")
            .replace("> largest", "< largest");
        let renamed = CPP.replace("total", "result");
        let references = [
            python(PYTHON),
            cpp(CPP),
            python("def bad("),
            cpp("int x;"),
            python(&changed),
            cpp(&renamed),
            python(PYTHON),
        ];
        let set = PlagiarismSnapshotSet {
            problem_id: "score".into(),
            total_students: references.len(),
            truncated: false,
            snapshots: references
                .iter()
                .enumerate()
                .map(|(i, reference)| StudentPlagiarismSnapshot {
                    learner_id: i.to_string(),
                    submission_id: format!("s{i}"),
                    lang_str: match reference.language {
                        Language::Python => "python3",
                        Language::Cpp => "cpp",
                    }
                    .into(),
                    source: reference.source.into(),
                })
                .collect(),
        };
        assert!(set.clone().compute_until(0.0, Instant::now()).is_none());
        for threshold in [0.0, 1.0] {
            PROFILE_CALLS.set(0);
            let report = compute_plagiarism_report(set.clone(), threshold);
            assert_eq!(PROFILE_CALLS.get(), references.len());
            assert!(set.matches_report(&report));
            assert_eq!(report.pairs_compared, 9);
            let expected = [(0, 6), (1, 5), (0, 4), (4, 6)];
            let count = if threshold == 1.0 { 2 } else { 4 };
            assert_eq!(report.pairs.len(), count);
            let round = |score: f64| (score * 1000.0).round() / 1000.0;
            for (pair, (i, j)) in report.pairs.iter().zip(expected) {
                let single = compare_problems(&[references[i]], &[references[j]]);
                let ev = single.best_match.unwrap();
                assert_eq!(pair.left_learner, i.to_string());
                assert_eq!(pair.right_learner, j.to_string());
                assert_eq!(pair.status, single.status);
                assert_eq!(pair.ordered_coverage, round(ev.ordered_coverage));
                assert_eq!(pair.linked_coverage, round(ev.linked_coverage));
                assert_eq!(pair.shared_fragments, ev.distinct_shared_fragments);
                assert_eq!(pair.linked_fragments, ev.distinct_linked_fragments);
            }
        }
    }

    #[test]
    fn finds_renamed_python_and_cpp_implementations() {
        let renamed = PYTHON
            .replace("values", "items")
            .replace("largest", "maximum")
            .replace("current", "double_value")
            .replace("total", "result")
            .replace("score", "calculate")
            .replace("    total", "    # comment\n    total");
        let python_result = compare_problems(&[python(PYTHON)], &[python(&renamed)]);
        assert_eq!(python_result.status, SimilarityStatus::StructuralCandidate);
        assert_eq!(python_result.best_match.unwrap().linked_coverage, 1.0);

        let renamed = CPP.replace("values", "data").replace("total", "result");
        let cpp_result = compare_problems(&[cpp(CPP)], &[cpp(&renamed)]);
        assert_eq!(cpp_result.status, SimilarityStatus::StructuralCandidate);
        assert_eq!(cpp_result.best_match.unwrap().linked_coverage, 1.0);
    }

    #[test]
    fn distinguishes_operator_control_and_identifier_reuse() {
        let changed = PYTHON
            .replace("* 2", "+ 2")
            .replace("> largest", "< largest")
            .replace("current - largest", "largest - total");
        let result = compare_problems(&[python(PYTHON)], &[python(&changed)]);
        assert_eq!(result.status, SimilarityStatus::WeakEvidence);

        let different_flow = PYTHON
            .replace("largest += current", "largest += total")
            .replace("total += current - largest", "total += largest - current")
            .replace("return total + largest", "return current + total");
        let result = compare_problems(&[python(PYTHON)], &[python(&different_flow)]);
        let evidence = result.best_match.unwrap();
        assert!(evidence.linked_coverage < evidence.ordered_coverage);
        assert_eq!(result.status, SimilarityStatus::WeakEvidence);
    }

    #[test]
    fn sequence_comparison_uses_order_and_discounts_repeated_shapes() {
        assert_eq!(ordered_overlap(&[1, 2, 3, 4], &[4, 3, 2, 1]), 1);
        let repeated = [
            Fragment {
                local: 1,
                linked: 3,
            },
            Fragment {
                local: 1,
                linked: 4,
            },
            Fragment {
                local: 2,
                linked: 5,
            },
        ];
        assert_eq!(
            distinct_in_order(&repeated, |fragment| fragment.linked),
            vec![3, 5]
        );
    }

    #[test]
    fn ignores_invalid_cross_language_and_thin_references() {
        let boilerplate = "n = int(input())\nfor i in range(n):\n    print(int(input()))";
        let invalid = "def calc(:\n    return 7";
        let result = compare_problems(
            &[python(boilerplate), python(invalid), cpp(CPP)],
            &[python(PYTHON), python(boilerplate)],
        );
        assert_eq!(result.status, SimilarityStatus::InsufficientEvidence);
        assert_eq!(result.comparable_pairs, 0);
        assert!(result.best_match.is_none());
        assert_eq!(
            result.left_references,
            vec![
                ReferenceStatus::InsufficientStructure,
                ReferenceStatus::InvalidSyntax,
                ReferenceStatus::Usable,
            ]
        );
    }

    #[test]
    fn stream_io_templates_do_not_supply_algorithm_evidence() {
        let template = r#"
int main() {
    int n, a, b;
    std::cin >> n;
    for (int i = 0; i < n; ++i) {
        std::cin >> a >> b;
        std::cout << a << ',' << b << '\n';
        std::cout << a + b << '\n';
        std::cout << a - b << '\n';
    }
}
"#;
        let result = compare_problems(&[cpp(template)], &[cpp(template)]);
        assert_eq!(result.status, SimilarityStatus::InsufficientEvidence);
    }

    #[test]
    fn selects_evidence_across_reference_approaches() {
        let different = PYTHON
            .replace("* 2", "// 3")
            .replace("+= current", "-= largest");
        let result = compare_problems(
            &[python(&different), cpp(CPP), python(PYTHON)],
            &[python("print(1)"), python(PYTHON)],
        );
        assert_eq!(result.status, SimilarityStatus::StructuralCandidate);
        assert_eq!(result.comparable_pairs, 2);
        let best = result.best_match.unwrap();
        assert_eq!((best.left_index, best.right_index), (2, 1));
    }

    #[test]
    fn ordered_overlap_prefix_suffix_fast_path_handles_edge_cases() {
        assert_eq!(ordered_overlap::<u64>(&[], &[1, 2]), 0);
        assert_eq!(ordered_overlap(&[1, 2, 3], &[1, 2, 3]), 3);
        assert_eq!(ordered_overlap(&[1, 9, 2, 3], &[1, 2, 8, 3]), 3);
        assert_eq!(ordered_overlap(&[1, 2, 3, 4, 5], &[1, 3, 5]), 3);
        assert_eq!(ordered_overlap(&[1, 3, 5], &[1, 2, 3, 4, 5]), 3);
    }

    #[test]
    fn tree_sitter_read_callback_never_panics_past_eof() {
        // Short Python and C++ snippets without trailing newlines or with multi-byte UTF-8
        // cause tree-sitter's C lexer to probe past slice length; callback must return &[] safely.
        let samples = [
            python("n = int(input())\nprint(n // 2)"),
            python("# 中文注释无换行\nx = 1 + 2"),
            python("a, b = map(int, input().split())\nprint(a + b)"),
            cpp("#include <iostream>\nint main(){int a,b;std::cin>>a>>b;std::cout<<a+b;}"),
            cpp("// 结尾中文注释\nint main() { return 0; }"),
        ];
        for i in 0..samples.len() {
            for j in 0..samples.len() {
                let _ = compare_problems(&[samples[i]], &[samples[j]]);
            }
        }
    }
}
