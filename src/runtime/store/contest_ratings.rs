use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::{contest::ContestFormat, standings, Principal, Result, StmtKey, Store};
use crate::contest_rating::{
    calculate_contest_ratings, contest_tier, RatingParticipant, INITIAL_RATING,
};

const CONTEST_RATINGS_STALE_SQL: &str = r#"SELECT
    EXISTS (
        SELECT 1
        FROM public.codenexus_v2_contests c
        LEFT JOIN public.codenexus_v2_contest_rating_runs r ON r.contest_id = c.contest_id
        WHERE c.ends_at <= EXTRACT(EPOCH FROM statement_timestamp())::bigint
          AND c.team_size_max = 1
          AND (c.freeze_at IS NULL OR c.unfrozen)
          AND (c.format <> 'OI' OR c.unfrozen)
          AND (r.contest_id IS NULL OR r.standings_revision <> c.standings_revision)
    )
    OR EXISTS (
        SELECT 1
        FROM public.codenexus_v2_contest_rating_runs r
        LEFT JOIN public.codenexus_v2_contests c ON c.contest_id = r.contest_id
        WHERE c.contest_id IS NULL
           OR c.team_size_max <> 1
           OR c.ends_at > EXTRACT(EPOCH FROM statement_timestamp())::bigint
           OR (c.freeze_at IS NOT NULL AND NOT c.unfrozen)
           OR (c.format = 'OI' AND NOT c.unfrozen)
    )"#;

const SETTLED_CONTESTS_SQL: &str = r#"SELECT contest_id, starts_at, ends_at, standings_revision, format
    FROM public.codenexus_v2_contests
    WHERE ends_at <= EXTRACT(EPOCH FROM statement_timestamp())::bigint
      AND team_size_max = 1
      AND (freeze_at IS NULL OR unfrozen)
      AND (format <> 'OI' OR unfrozen)
    ORDER BY ends_at ASC, contest_id COLLATE "C" ASC"#;

const CONTEST_RANKINGS_SQL: &str = r#"SELECT
    rank() OVER (ORDER BY cr.rating DESC) AS rank,
    n.display_name,
    cr.rating,
    cr.max_rating,
    cr.contests_rated,
    cr.last_delta
FROM public.codenexus_v2_contest_ratings cr
JOIN public.codenexus_v2_practice_ranking_names n ON n.account_id = cr.account_id
JOIN public.codenexus_v2_accounts a ON a.id = cr.account_id AND a.enabled
WHERE cr.contests_rated > 0
ORDER BY cr.rating DESC, cr.max_rating DESC, cr.contests_rated DESC, n.display_name COLLATE "C", cr.account_id COLLATE "C"
LIMIT $2 OFFSET $1"#;

const PERSONAL_CONTEST_RATING_SQL: &str = r#"SELECT rating, max_rating, contests_rated, last_delta
FROM public.codenexus_v2_contest_ratings
WHERE account_id = $1"#;

const PERSONAL_CONTEST_HISTORY_SQL: &str = r#"SELECT
    h.contest_id,
    COALESCE(NULLIF(btrim(c.title), ''), h.contest_id) AS title,
    c.format,
    h.rank,
    h.rating_before,
    h.rating_after,
    h.delta,
    h.performance,
    h.settled_at
FROM public.codenexus_v2_contest_rating_history h
JOIN public.codenexus_v2_contests c ON c.contest_id = h.contest_id
WHERE h.account_id = $1
ORDER BY h.settled_at DESC, h.contest_id COLLATE "C" DESC
LIMIT 100"#;

#[derive(Debug, Serialize)]
pub struct ContestRankingEntry {
    pub rank: i64,
    pub display_name: String,
    pub rating: i32,
    pub tier_id: &'static str,
    pub tier: &'static str,
    pub max_rating: i32,
    pub contests_rated: i32,
    pub last_delta: i32,
}

#[derive(Debug, Serialize)]
pub struct ContestRankingPage {
    pub entries: Vec<ContestRankingEntry>,
    pub next_offset: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct ContestRatingHistoryItem {
    pub contest_id: String,
    pub title: String,
    pub format: String,
    pub rank: i64,
    pub rating_before: i32,
    pub rating_after: i32,
    pub delta: i32,
    pub performance: i32,
    pub settled_at: i64,
}

#[derive(Debug, Serialize)]
pub struct PersonalContestRating {
    pub rating: Option<i32>,
    pub max_rating: Option<i32>,
    pub contests_rated: i32,
    pub last_delta: Option<i32>,
    pub tier_id: Option<&'static str>,
    pub tier: Option<&'static str>,
    pub history: Vec<ContestRatingHistoryItem>,
}

#[derive(Clone)]
struct RunningRating {
    rating: i32,
    max_rating: i32,
    contests_rated: i32,
    last_delta: i32,
    last_contest_id: String,
    updated_at: i64,
}

impl Store {
    /// Lazily synchronize Elo contest ratings whenever ended unfrozen contests
    /// are unsettled or have updated standings revisions.
    pub fn sync_contest_ratings(&mut self) -> Result<()> {
        let stale: bool = self
            .client
            .query_one(CONTEST_RATINGS_STALE_SQL, &[])?
            .get(0);
        if !stale {
            return Ok(());
        }

        let mut tx = self.client.transaction()?;
        let locked: bool = tx
            .query_one("SELECT pg_try_advisory_xact_lock(1129207347::bigint)", &[])?
            .get(0);
        if !locked {
            // Another request is actively recomputing ratings; serve the current committed snapshot
            // immediately instead of stalling read callers behind the advisory lock.
            tx.rollback()?;
            return Ok(());
        }
        let still_stale: bool = tx.query_one(CONTEST_RATINGS_STALE_SQL, &[])?.get(0);
        if !still_stale {
            tx.commit()?;
            return Ok(());
        }

        tx.execute(
            "DELETE FROM public.codenexus_v2_contest_rating_history",
            &[],
        )?;
        tx.execute("DELETE FROM public.codenexus_v2_contest_ratings", &[])?;
        tx.execute("DELETE FROM public.codenexus_v2_contest_rating_runs", &[])?;

        let valid_accounts: HashSet<String> = tx
            .query("SELECT id FROM public.codenexus_v2_accounts", &[])?
            .into_iter()
            .map(|r| r.get::<_, String>(0))
            .collect();

        let contests = tx.query(SETTLED_CONTESTS_SQL, &[])?;
        let mut ratings: HashMap<String, RunningRating> = HashMap::new();

        for row in contests {
            let contest_id: String = row.get("contest_id");
            let starts_at: i64 = row.get("starts_at");
            let ends_at: i64 = row.get("ends_at");
            let revision: i64 = row.get("standings_revision");
            let format = ContestFormat::from_db(row.get::<_, &str>("format"));

            let board = standings::calculate_final_for_rating(
                &mut tx,
                &contest_id,
                starts_at,
                format,
                revision,
            )?;

            let participants: Vec<RatingParticipant> = board
                .rows
                .iter()
                .filter(|r| valid_accounts.contains(&r.learner_id))
                .map(|r| {
                    let old_rating = ratings
                        .get(&r.learner_id)
                        .map(|curr| curr.rating)
                        .unwrap_or(INITIAL_RATING);
                    RatingParticipant {
                        account_id: r.learner_id.clone(),
                        rank: r.rank,
                        old_rating,
                    }
                })
                .collect();

            let changes = calculate_contest_ratings(&participants);
            for ch in &changes {
                tx.execute(
                    "INSERT INTO public.codenexus_v2_contest_rating_history
                     (contest_id, account_id, rank, rating_before, rating_after, delta, performance, settled_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                    &[
                        &contest_id,
                        &ch.account_id,
                        &ch.rank,
                        &ch.old_rating,
                        &ch.new_rating,
                        &ch.delta,
                        &ch.performance,
                        &ends_at,
                    ],
                )?;

                ratings
                    .entry(ch.account_id.clone())
                    .and_modify(|curr| {
                        curr.rating = ch.new_rating;
                        if ch.new_rating > curr.max_rating {
                            curr.max_rating = ch.new_rating;
                        }
                        curr.contests_rated += 1;
                        curr.last_delta = ch.delta;
                        curr.last_contest_id = contest_id.clone();
                        curr.updated_at = ends_at;
                    })
                    .or_insert_with(|| RunningRating {
                        rating: ch.new_rating,
                        max_rating: ch.new_rating,
                        contests_rated: 1,
                        last_delta: ch.delta,
                        last_contest_id: contest_id.clone(),
                        updated_at: ends_at,
                    });
            }

            tx.execute(
                "INSERT INTO public.codenexus_v2_contest_rating_runs
                 (contest_id, standings_revision, participant_count, settled_at)
                 VALUES ($1, $2, $3, $4)",
                &[
                    &contest_id,
                    &revision,
                    &i32::try_from(changes.len()).unwrap_or(i32::MAX),
                    &ends_at,
                ],
            )?;
        }

        for (account_id, curr) in ratings {
            tx.execute(
                "INSERT INTO public.codenexus_v2_contest_ratings
                 (account_id, rating, max_rating, contests_rated, last_delta, last_contest_id, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
                &[
                    &account_id,
                    &curr.rating,
                    &curr.max_rating,
                    &curr.contests_rated,
                    &curr.last_delta,
                    &curr.last_contest_id,
                    &curr.updated_at,
                ],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn contest_rankings(&mut self, offset: i64, limit: u16) -> Result<ContestRankingPage> {
        if !(0..=i64::MAX - 100).contains(&offset) || !(1..=100).contains(&limit) {
            return Err("invalid contest rankings page".into());
        }
        self.sync_contest_ratings()?;
        let stmt = self.prepare_cached(StmtKey::ContestRankings, CONTEST_RANKINGS_SQL)?;
        let rows = self
            .client
            .query(&stmt, &[&offset, &(i64::from(limit) + 1)])?;
        let next_offset = (rows.len() > usize::from(limit)).then_some(offset + i64::from(limit));
        let entries = rows
            .iter()
            .take(usize::from(limit))
            .map(|row| {
                let rating = row.get("rating");
                let tier = contest_tier(rating);
                ContestRankingEntry {
                    rank: row.get("rank"),
                    display_name: row.get("display_name"),
                    rating,
                    tier_id: tier.id,
                    tier: tier.name,
                    max_rating: row.get("max_rating"),
                    contests_rated: row.get("contests_rated"),
                    last_delta: row.get("last_delta"),
                }
            })
            .collect();
        Ok(ContestRankingPage {
            entries,
            next_offset,
        })
    }

    pub fn personal_contest_rating(&mut self, viewer: &Principal) -> Result<PersonalContestRating> {
        self.sync_contest_ratings()?;
        let summary_stmt =
            self.prepare_cached(StmtKey::PersonalContestRating, PERSONAL_CONTEST_RATING_SQL)?;
        let summary = self.client.query_opt(&summary_stmt, &[&viewer.id()])?;

        let history_stmt = self.prepare_cached(
            StmtKey::PersonalContestRatingHistory,
            PERSONAL_CONTEST_HISTORY_SQL,
        )?;
        let history = self
            .client
            .query(&history_stmt, &[&viewer.id()])?
            .into_iter()
            .map(|row| ContestRatingHistoryItem {
                contest_id: row.get("contest_id"),
                title: row.get("title"),
                format: row.get("format"),
                rank: row.get("rank"),
                rating_before: row.get("rating_before"),
                rating_after: row.get("rating_after"),
                delta: row.get("delta"),
                performance: row.get("performance"),
                settled_at: row.get("settled_at"),
            })
            .collect();

        if let Some(row) = summary {
            let rating: i32 = row.get("rating");
            let max_rating: i32 = row.get("max_rating");
            let contests_rated: i32 = row.get("contests_rated");
            let last_delta: i32 = row.get("last_delta");
            let tier = contest_tier(rating);
            Ok(PersonalContestRating {
                rating: Some(rating),
                max_rating: Some(max_rating),
                contests_rated,
                last_delta: Some(last_delta),
                tier_id: Some(tier.id),
                tier: Some(tier.name),
                history,
            })
        } else {
            Ok(PersonalContestRating {
                rating: None,
                max_rating: None,
                contests_rated: 0,
                last_delta: None,
                tier_id: None,
                tier: None,
                history,
            })
        }
    }
}
