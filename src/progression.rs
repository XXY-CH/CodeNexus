//! Display classifications from the V2 product specification. Permission checks
//! belong to the calling service and do not depend on these classifications.

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    Gray,
    Green,
    Blue,
    Purple,
    Orange,
    Red,
    Yellow,
    DarkGray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Unrated,
    Introductory,
    Basic,
    Intermediate,
    Advanced,
    Challenge,
    Elite,
    Extreme,
}

impl Difficulty {
    pub fn label(self) -> (&'static str, Color) {
        match self {
            Self::Unrated => ("待评定", Color::Gray),
            Self::Introductory => ("入门", Color::Red),
            Self::Basic => ("基础", Color::Orange),
            Self::Intermediate => ("进阶", Color::Yellow),
            Self::Advanced => ("提高", Color::Green),
            Self::Challenge => ("挑战", Color::Blue),
            Self::Elite => ("竞赛精英", Color::Purple),
            Self::Extreme => ("极难", Color::DarkGray),
        }
    }

    /// Weighted practice score awarded once per distinct solved public problem.
    pub fn practice_points(self) -> u64 {
        match self {
            Self::Unrated => 0,
            Self::Introductory => 1,
            Self::Basic => 2,
            Self::Intermediate => 5,
            Self::Advanced => 10,
            Self::Challenge => 20,
            Self::Elite => 35,
            Self::Extreme => 50,
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "unrated" => Some(Self::Unrated),
            "introductory" => Some(Self::Introductory),
            "basic" => Some(Self::Basic),
            "intermediate" => Some(Self::Intermediate),
            "advanced" => Some(Self::Advanced),
            "challenge" => Some(Self::Challenge),
            "elite" => Some(Self::Elite),
            "extreme" => Some(Self::Extreme),
            _ => None,
        }
    }
}

pub fn practice_score_from_counts(
    counts: &std::collections::BTreeMap<Difficulty, i64>,
) -> u64 {
    counts
        .iter()
        .map(|(&difficulty, &count)| {
            u64::try_from(count.max(0)).unwrap_or(0) * difficulty.practice_points()
        })
        .sum()
}

pub fn practice_score_from_difficulty_keys(
    counts: &std::collections::BTreeMap<String, i64>,
) -> u64 {
    counts
        .iter()
        .map(|(key, &count)| {
            let pts = Difficulty::from_key(key).map_or(0, Difficulty::practice_points);
            u64::try_from(count.max(0)).unwrap_or(0) * pts
        })
        .sum()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserLevel {
    pub name: &'static str,
    pub color: Color,
    pub remaining_to_next: Option<usize>,
}

/// Pass the weighted practice score summed over distinct visible public solves.
pub fn user_level(practice_score: usize) -> UserLevel {
    let (name, color, next) = match practice_score {
        0..20 => ("起步", Color::Gray, Some(20)),
        20..100 => ("勤练", Color::Green, Some(100)),
        100..300 => ("熟练", Color::Blue, Some(300)),
        300..800 => ("能手", Color::Purple, Some(800)),
        800..2000 => ("高手", Color::Orange, Some(2000)),
        _ => ("资深", Color::Red, None),
    };
    UserLevel {
        name,
        color,
        remaining_to_next: next.map(|limit| limit - practice_score),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn difficulty_points_follow_steep_weighted_ladder() {
        assert_eq!(Difficulty::Unrated.practice_points(), 0);
        assert_eq!(Difficulty::Introductory.practice_points(), 1);
        assert_eq!(Difficulty::Basic.practice_points(), 2);
        assert_eq!(Difficulty::Intermediate.practice_points(), 5);
        assert_eq!(Difficulty::Advanced.practice_points(), 10);
        assert_eq!(Difficulty::Challenge.practice_points(), 20);
        assert_eq!(Difficulty::Elite.practice_points(), 35);
        assert_eq!(Difficulty::Extreme.practice_points(), 50);

        let mut counts = BTreeMap::new();
        counts.insert(Difficulty::Introductory, 3);
        counts.insert(Difficulty::Challenge, 2);
        counts.insert(Difficulty::Unrated, 4);
        assert_eq!(practice_score_from_counts(&counts), 43);
    }

    #[test]
    fn promotion_uses_weighted_practice_score_and_stops_at_the_last_level() {
        assert_eq!(user_level(19).remaining_to_next, Some(1));
        assert_eq!(user_level(20).color, Color::Green);
        assert_eq!(user_level(100).color, Color::Blue);
        assert_eq!(user_level(300).color, Color::Purple);
        assert_eq!(user_level(800).color, Color::Orange);
        assert_eq!(user_level(1999).remaining_to_next, Some(1));
        assert_eq!(user_level(2000).color, Color::Red);
        assert_eq!(user_level(2000).remaining_to_next, None);
    }
}
