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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserLevel {
    pub name: &'static str,
    pub color: Color,
    pub remaining_to_next: Option<usize>,
}

/// Pass the distinct problem count from [crate::judging::public_solved_count].
pub fn user_level(public_solved: usize) -> UserLevel {
    let (name, color, next) = match public_solved {
        0..10 => ("起步", Color::Gray, Some(10)),
        10..30 => ("勤练", Color::Green, Some(30)),
        30..75 => ("熟练", Color::Blue, Some(75)),
        75..150 => ("能手", Color::Purple, Some(150)),
        150..300 => ("高手", Color::Orange, Some(300)),
        _ => ("资深", Color::Red, None),
    };
    UserLevel {
        name,
        color,
        remaining_to_next: next.map(|limit| limit - public_solved),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotion_uses_distinct_public_solves_and_stops_at_the_last_level() {
        assert_eq!(user_level(9).remaining_to_next, Some(1));
        assert_eq!(user_level(10).color, Color::Green);
        assert_eq!(user_level(299).remaining_to_next, Some(1));
        assert_eq!(user_level(300).remaining_to_next, None);
    }
}
