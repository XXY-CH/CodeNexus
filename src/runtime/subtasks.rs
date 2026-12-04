use serde::{Deserialize, Serialize};

use super::Result;

/// Consecutive groups partition the version's cases in declaration order. A
/// group earns its weight only when every case in it passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subtask {
    pub case_count: u16,
    pub score_basis_points: u16,
}

pub(crate) fn validate_subtasks(subtasks: &[Subtask], case_count: usize) -> Result<()> {
    if subtasks.is_empty() {
        return Ok(());
    }
    if subtasks.len() > case_count
        || subtasks
            .iter()
            .any(|s| s.case_count == 0 || s.score_basis_points == 0)
        || subtasks
            .iter()
            .map(|s| usize::from(s.case_count))
            .sum::<usize>()
            != case_count
        || subtasks
            .iter()
            .map(|s| usize::from(s.score_basis_points))
            .sum::<usize>()
            != 10_000
    {
        return Err(
            "subtasks must cover each case once and their positive weights must sum to 10000"
                .into(),
        );
    }
    Ok(())
}

/// Positive partial credit must be the sum of whole, independently passed groups.
pub(crate) fn reachable_partial_score(subtasks: &[Subtask], points: u16) -> bool {
    let target = usize::from(points);
    let mut reachable = vec![false; target + 1];
    reachable[0] = true;
    for subtask in subtasks {
        let weight = usize::from(subtask.score_basis_points);
        for total in (weight..=target).rev() {
            reachable[total] |= reachable[total - weight];
        }
        if reachable[target] {
            return true;
        }
    }
    false
}
