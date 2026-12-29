use serde::{Deserialize, Serialize};

use super::Result;

/// Consecutive groups partition the version's cases in declaration order. A
/// group earns its weight only when every case in it passes AND all prerequisite
/// subtasks in `depends_on` (strictly earlier 0-based indices) passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subtask {
    pub case_count: u16,
    pub score_basis_points: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<u16>,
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
    for (idx, subtask) in subtasks.iter().enumerate() {
        let mut seen = std::collections::BTreeSet::new();
        for &dep in &subtask.depends_on {
            if usize::from(dep) >= idx || !seen.insert(dep) {
                return Err(
                    "subtask dependencies must reference strictly earlier subtasks without duplicates"
                        .into(),
                );
            }
        }
    }
    Ok(())
}

/// Positive partial credit must be the sum of whole passed groups respecting dependencies.
pub(crate) fn reachable_partial_score(subtasks: &[Subtask], points: u16) -> bool {
    let has_deps = subtasks.iter().any(|s| !s.depends_on.is_empty());
    if has_deps && subtasks.len() <= 20 {
        let n = subtasks.len();
        for mask in 1usize..(1usize << n) {
            let mut valid = true;
            let mut sum: u32 = 0;
            for (i, s) in subtasks.iter().enumerate() {
                if (mask & (1 << i)) != 0 {
                    if s.depends_on
                        .iter()
                        .any(|&d| (mask & (1 << usize::from(d))) == 0)
                    {
                        valid = false;
                        break;
                    }
                    sum += u32::from(s.score_basis_points);
                }
            }
            if valid && sum == u32::from(points) {
                return true;
            }
        }
        return false;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_dag_dependencies_and_reachability() {
        let valid = vec![
            Subtask {
                case_count: 2,
                score_basis_points: 3000,
                depends_on: vec![],
            },
            Subtask {
                case_count: 3,
                score_basis_points: 7000,
                depends_on: vec![0],
            },
        ];
        assert!(validate_subtasks(&valid, 5).is_ok());
        assert!(reachable_partial_score(&valid, 3000));
        assert!(!reachable_partial_score(&valid, 7000));

        let cycle = vec![
            Subtask {
                case_count: 2,
                score_basis_points: 5000,
                depends_on: vec![0],
            },
            Subtask {
                case_count: 2,
                score_basis_points: 5000,
                depends_on: vec![],
            },
        ];
        assert!(validate_subtasks(&cycle, 4).is_err());
    }
}
