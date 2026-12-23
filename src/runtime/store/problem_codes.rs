use std::fmt;

use serde::{Deserialize, Serialize};

use super::{Result, Store};
use crate::progression::Difficulty;

pub const MAX_ALLOCATE_BATCH: usize = 50;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum ProblemPrefix {
    /// Public main catalog problem (`P1001`)
    #[default]
    #[serde(rename = "P", alias = "p")]
    P,
    /// Beginner / introductory track problem (`B1001`)
    #[serde(rename = "B", alias = "b")]
    B,
    /// Teacher private / classroom problem (`T1001`)
    #[serde(rename = "T", alias = "t")]
    T,
    /// Imported / legacy UOJ problem (`U1001`)
    #[serde(rename = "U", alias = "u")]
    U,
}

impl ProblemPrefix {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::P => "P",
            Self::B => "B",
            Self::T => "T",
            Self::U => "U",
        }
    }

    pub const fn for_difficulty(difficulty: Difficulty) -> Self {
        match difficulty {
            Difficulty::Introductory | Difficulty::Basic => Self::B,
            _ => Self::P,
        }
    }
}

impl fmt::Display for ProblemPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn format_problem_code(prefix: ProblemPrefix, number: i32) -> String {
    format!("{}{:04}", prefix.as_str(), number)
}

fn problem_id_in_use(tx: &mut postgres::Transaction<'_>, candidate: &str) -> Result<bool> {
    let exists: bool = tx
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM public.codenexus_v2_problem_authors WHERE lower(problem_id) = lower($1)
                UNION ALL
                SELECT 1 FROM public.codenexus_v2_problem_drafts WHERE lower(problem_id) = lower($1)
                UNION ALL
                SELECT 1 FROM public.codenexus_v2_problem_versions WHERE lower(problem_id) = lower($1)
                UNION ALL
                SELECT 1 FROM public.codenexus_v2_public_catalog WHERE lower(problem_id) = lower($1)
            )",
            &[&candidate],
        )?
        .get(0);
    Ok(exists)
}

impl Store {
    /// Atomically allocate `count` (1..=50) unused standard problem codes such as `P1001`,
    /// advancing the prefix sequence while skipping any manually created colliding IDs.
    pub fn allocate_problem_ids(
        &mut self,
        prefix: ProblemPrefix,
        count: usize,
    ) -> Result<Vec<String>> {
        if !(1..=MAX_ALLOCATE_BATCH).contains(&count) {
            return Err(format!("count must be between 1 and {MAX_ALLOCATE_BATCH}").into());
        }
        let mut tx = self.client.transaction()?;
        let row = tx.query_one(
            "SELECT next_number FROM public.codenexus_v2_problem_sequences
             WHERE prefix = $1 FOR UPDATE",
            &[&prefix.as_str()],
        )?;
        let mut current: i32 = row.get(0);
        let mut allocated = Vec::with_capacity(count);
        while allocated.len() < count {
            let candidate = format_problem_code(prefix, current);
            current = current.checked_add(1).ok_or("problem sequence overflow")?;
            if !problem_id_in_use(&mut tx, &candidate)? {
                allocated.push(candidate);
            }
        }
        tx.execute(
            "UPDATE public.codenexus_v2_problem_sequences
             SET next_number = $2
             WHERE prefix = $1",
            &[&prefix.as_str(), &current],
        )?;
        tx.commit()?;
        Ok(allocated)
    }

    /// Preview the next available standard problem code without consuming the sequence.
    /// Ideal for AI draft suggestions that a teacher may discard.
    pub fn peek_next_problem_id(&mut self, prefix: ProblemPrefix) -> Result<String> {
        let mut tx = self.client.transaction()?;
        let row = tx.query_one(
            "SELECT next_number FROM public.codenexus_v2_problem_sequences
             WHERE prefix = $1",
            &[&prefix.as_str()],
        )?;
        let mut current: i32 = row.get(0);
        loop {
            let candidate = format_problem_code(prefix, current);
            if !problem_id_in_use(&mut tx, &candidate)? {
                return Ok(candidate);
            }
            current = current.checked_add(1).ok_or("problem sequence overflow")?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_standard_four_digit_and_overflow_codes() {
        assert_eq!(format_problem_code(ProblemPrefix::P, 1001), "P1001");
        assert_eq!(format_problem_code(ProblemPrefix::B, 1001), "B1001");
        assert_eq!(format_problem_code(ProblemPrefix::T, 9999), "T9999");
        assert_eq!(format_problem_code(ProblemPrefix::U, 10000), "U10000");
    }

    #[test]
    fn parses_case_insensitive_prefix_aliases() {
        assert_eq!(
            serde_json::from_str::<ProblemPrefix>("\"p\"").unwrap(),
            ProblemPrefix::P
        );
        assert_eq!(
            serde_json::from_str::<ProblemPrefix>("\"T\"").unwrap(),
            ProblemPrefix::T
        );
        assert_eq!(
            serde_json::from_str::<ProblemPrefix>("\"u\"").unwrap(),
            ProblemPrefix::U
        );
        assert!(serde_json::from_str::<ProblemPrefix>("\"X\"").is_err());
    }
}
