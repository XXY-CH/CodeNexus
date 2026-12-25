//! Evaluate the shipped structural-candidate rule on manually labeled problem pairs.
use std::{
    env,
    fs::File,
    io::{self, BufRead, BufReader},
};

use codenexus_core::{
    runtime::Result,
    similarity::{compare_problems, Language, ReferenceSolution, SimilarityStatus},
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Solution {
    language: Language,
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    related: bool,
    left: Vec<Solution>,
    right: Vec<Solution>,
}

#[derive(Default, Serialize)]
struct Counts {
    true_positive: u64,
    false_positive: u64,
    true_negative: u64,
    false_negative: u64,
    insufficient_positive: u64,
    insufficient_negative: u64,
}

fn references(items: &[Solution]) -> Result<Vec<ReferenceSolution<'_>>> {
    if items.is_empty() || items.len() > 8 {
        return Err("each side needs 1..8 reference solutions".into());
    }
    Ok(items
        .iter()
        .map(|item| ReferenceSolution {
            language: item.language,
            source: &item.source,
        })
        .collect())
}

fn fraction(n: u64, d: u64) -> Option<f64> {
    if d == 0 {
        return None;
    }
    Some(n as f64 / d as f64)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [path] = args.as_slice() else {
        return Err("usage: codenexus-eval-similarity labeled-pairs.jsonl".into());
    };
    let mut counts = Counts::default();
    let mut pairs = 0;
    for (index, line) in BufReader::new(File::open(path)?).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let pair: Pair =
            serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", index + 1))?;
        let observed = compare_problems(&references(&pair.left)?, &references(&pair.right)?).status;
        match (pair.related, observed) {
            (true, SimilarityStatus::StructuralCandidate) => counts.true_positive += 1,
            (false, SimilarityStatus::StructuralCandidate) => counts.false_positive += 1,
            (true, SimilarityStatus::WeakEvidence) => counts.false_negative += 1,
            (false, SimilarityStatus::WeakEvidence) => counts.true_negative += 1,
            (true, SimilarityStatus::InsufficientEvidence) => counts.insufficient_positive += 1,
            (false, SimilarityStatus::InsufficientEvidence) => counts.insufficient_negative += 1,
        }
        pairs += 1;
    }
    if pairs == 0 {
        return Err("dataset contains no labeled problem pairs".into());
    }
    let report = serde_json::json!({
        "pairs": pairs, "counts": counts,
        "coverage": fraction(pairs-counts.insufficient_positive-counts.insufficient_negative, pairs),
        "candidate_precision": fraction(counts.true_positive, counts.true_positive+counts.false_positive),
        "candidate_recall": fraction(counts.true_positive, counts.true_positive+counts.false_negative+counts.insufficient_positive),
        "false_positive_rate": fraction(counts.false_positive, counts.false_positive+counts.true_negative+counts.insufficient_negative),
    });
    serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
    println!();
    Ok(())
}
