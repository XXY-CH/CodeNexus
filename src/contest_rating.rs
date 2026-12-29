//! Codeforces-style multiplayer Elo rating calculation for official contests.
//!
//! Contest ratings are strictly isolated from public practice scores.

use crate::progression::Color;

pub const INITIAL_RATING: i32 = 1500;
pub const MIN_RATING: i32 = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingParticipant {
    pub account_id: String,
    pub rank: i64,
    pub old_rating: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingChange {
    pub account_id: String,
    pub rank: i64,
    pub old_rating: i32,
    pub new_rating: i32,
    pub delta: i32,
    pub performance: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContestTier {
    pub id: &'static str,
    pub name: &'static str,
    pub color: Color,
    pub min_rating: i32,
}

pub fn contest_tier(rating: i32) -> ContestTier {
    match rating {
        ..1200 => ContestTier {
            id: "newbie",
            name: "新手",
            color: Color::Gray,
            min_rating: 0,
        },
        1200..1400 => ContestTier {
            id: "pupil",
            name: "见习",
            color: Color::Green,
            min_rating: 1200,
        },
        1400..1600 => ContestTier {
            id: "specialist",
            name: "专精",
            color: Color::Blue,
            min_rating: 1400,
        },
        1600..1900 => ContestTier {
            id: "expert",
            name: "专家",
            color: Color::Blue,
            min_rating: 1600,
        },
        1900..2100 => ContestTier {
            id: "candidate_master",
            name: "候选大师",
            color: Color::Purple,
            min_rating: 1900,
        },
        2100..2400 => ContestTier {
            id: "master",
            name: "大师",
            color: Color::Orange,
            min_rating: 2100,
        },
        _ => ContestTier {
            id: "grandmaster",
            name: "特级大师",
            color: Color::Red,
            min_rating: 2400,
        },
    }
}

fn win_probability(ra: f64, rb: f64) -> f64 {
    1.0 / (1.0 + 10.0_f64.powf((rb - ra) / 400.0))
}

fn expected_seed(ratings: &[f64], skip_index: usize, candidate_rating: f64) -> f64 {
    let mut seed = 1.0;
    for (idx, &other_rating) in ratings.iter().enumerate() {
        if idx != skip_index {
            // Expected number of opponents who finish ahead of candidate.
            seed += win_probability(other_rating, candidate_rating);
        }
    }
    seed
}

fn performance_rating_for_target_rank(ratings: &[f64], skip_index: usize, target_rank: f64) -> f64 {
    let mut lo = 1.0_f64;
    let mut hi = 5000.0_f64;
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if expected_seed(ratings, skip_index, mid) < target_rank {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Compute post-contest multiplayer Elo rating updates.
///
/// Requires at least 2 participants; solo or empty contests return no changes.
pub fn calculate_contest_ratings(participants: &[RatingParticipant]) -> Vec<RatingChange> {
    let n = participants.len();
    if n < 2 {
        return Vec::new();
    }

    // Sort indices by rank ascending (ties share average 1-based placement).
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        participants[a]
            .rank
            .cmp(&participants[b].rank)
            .then_with(|| participants[a].account_id.cmp(&participants[b].account_id))
    });

    let mut effective_ranks = vec![1.0_f64; n];
    let mut pos = 0;
    while pos < n {
        let rank_val = participants[order[pos]].rank;
        let start = pos;
        while pos < n && participants[order[pos]].rank == rank_val {
            pos += 1;
        }
        let avg_rank = ((start + 1) as f64 + pos as f64) * 0.5;
        for &idx in &order[start..pos] {
            effective_ranks[idx] = avg_rank;
        }
    }

    let ratings: Vec<f64> = participants
        .iter()
        .map(|p| f64::from(p.old_rating))
        .collect();
    let mut raw_deltas = vec![0.0_f64; n];
    let mut performances = vec![INITIAL_RATING; n];

    for i in 0..n {
        let seed = expected_seed(&ratings, i, ratings[i]);
        let target_rank = (seed * effective_ranks[i]).sqrt();
        let perf = performance_rating_for_target_rank(&ratings, i, target_rank);
        performances[i] = perf.round().clamp(1.0, 5000.0) as i32;
        raw_deltas[i] = (perf - ratings[i]) * 0.5;
    }

    // Zero-sum conservation adjustment in floating point before rounding to avoid rounding bias.
    let sum_delta: f64 = raw_deltas.iter().sum();
    let avg_adjust = -sum_delta / n as f64;
    for d in &mut raw_deltas {
        *d += avg_adjust;
    }

    // Cap extreme shifts on the top tier slightly to prevent runaway inflation in large fields.
    let mut by_rating: Vec<usize> = (0..n).collect();
    by_rating.sort_by(|&a, &b| {
        participants[b]
            .old_rating
            .cmp(&participants[a].old_rating)
            .then_with(|| participants[a].account_id.cmp(&participants[b].account_id))
    });
    let top_count = (4 * n)
        .min(((n as f64).sqrt().round() as usize).max(1))
        .min(n);
    if n >= 4 && top_count < n {
        let top_sum: f64 = by_rating[..top_count]
            .iter()
            .map(|&idx| raw_deltas[idx])
            .sum();
        let top_adjust = (-top_sum / top_count as f64).clamp(-10.0, 0.0);
        if top_adjust != 0.0 {
            for d in &mut raw_deltas {
                *d += top_adjust;
            }
        }
    }

    participants
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let rounded_delta = raw_deltas[i].round() as i32;
            let new_rating = (p.old_rating + rounded_delta).max(MIN_RATING);
            RatingChange {
                account_id: p.account_id.clone(),
                rank: p.rank,
                old_rating: p.old_rating,
                new_rating,
                delta: new_rating - p.old_rating,
                performance: performances[i],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contest_tier_ids_and_legacy_names_match_rating_boundaries() {
        let tiers = [
            (0, "newbie", "新手"),
            (1200, "pupil", "见习"),
            (1400, "specialist", "专精"),
            (1600, "expert", "专家"),
            (1900, "candidate_master", "候选大师"),
            (2100, "master", "大师"),
            (2400, "grandmaster", "特级大师"),
        ];
        for (index, &(min, id, name)) in tiers.iter().enumerate() {
            let tier = contest_tier(min);
            assert_eq!((tier.min_rating, tier.id, tier.name), (min, id, name));
            if index > 0 {
                assert_eq!(contest_tier(min - 1).id, tiers[index - 1].1);
            }
        }
    }

    fn p(id: &str, rank: i64, old_rating: i32) -> RatingParticipant {
        RatingParticipant {
            account_id: id.to_owned(),
            rank,
            old_rating,
        }
    }

    #[test]
    fn solo_contest_produces_no_rating_changes() {
        assert!(calculate_contest_ratings(&[]).is_empty());
        assert!(calculate_contest_ratings(&[p("a", 1, 1500)]).is_empty());
    }

    #[test]
    fn equal_rated_two_player_match_is_symmetric() {
        let res = calculate_contest_ratings(&[p("winner", 1, 1500), p("loser", 2, 1500)]);
        assert_eq!(res.len(), 2);
        assert!(res[0].delta > 0, "winner should gain rating: {:?}", res[0]);
        assert!(res[1].delta < 0, "loser should lose rating: {:?}", res[1]);
        assert_eq!(res[0].delta, -res[1].delta);
    }

    #[test]
    fn tied_players_with_same_rating_get_zero_delta() {
        let res = calculate_contest_ratings(&[p("a", 1, 1500), p("b", 1, 1500)]);
        assert_eq!(res[0].delta, 0);
        assert_eq!(res[1].delta, 0);
    }

    #[test]
    fn underdog_upset_awards_larger_gain_than_expected_win() {
        let upset = calculate_contest_ratings(&[p("underdog", 1, 1200), p("favorite", 2, 1800)]);
        let expected = calculate_contest_ratings(&[p("favorite", 1, 1800), p("underdog", 2, 1200)]);
        assert!(
            upset[0].delta > expected[0].delta,
            "upset delta {} should exceed expected delta {}",
            upset[0].delta,
            expected[0].delta
        );
    }

    #[test]
    fn four_player_field_preserves_monotonicity_and_floor() {
        let res = calculate_contest_ratings(&[
            p("first", 1, 1500),
            p("second", 2, 1500),
            p("third", 3, 1500),
            p("fourth", 4, 1500),
        ]);
        assert!(res[0].new_rating > res[1].new_rating);
        assert!(res[1].new_rating > res[2].new_rating);
        assert!(res[2].new_rating > res[3].new_rating);

        let floor_res = calculate_contest_ratings(&[p("strong", 1, 2200), p("floor", 2, 105)]);
        assert!(floor_res[1].new_rating >= MIN_RATING);
    }
}
