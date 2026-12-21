use serde::Serialize;

use super::{Principal, Result, StmtKey, Store};

const PRACTICE_RANKINGS_SQL: &str = r#"WITH distinct_solves AS (
    SELECT DISTINCT n.account_id, n.display_name, e.problem_id
    FROM public.codenexus_v2_practice_ranking_names n
    JOIN public.codenexus_v2_accounts a ON a.id=n.account_id AND a.enabled
    JOIN public.codenexus_v2_practice_evidence e ON e.owner=n.account_id AND e.solved
), scores AS (
    SELECT d.account_id, d.display_name,
           count(*) AS solved,
           COALESCE(SUM(CASE c.difficulty
               WHEN 'introductory' THEN 1
               WHEN 'basic' THEN 2
               WHEN 'intermediate' THEN 5
               WHEN 'advanced' THEN 10
               WHEN 'challenge' THEN 20
               WHEN 'elite' THEN 35
               WHEN 'extreme' THEN 50
               ELSE 0
           END), 0)::bigint AS score
    FROM distinct_solves d
    JOIN public.codenexus_v2_visible_catalog c ON c.problem_id=d.problem_id
    GROUP BY d.account_id, d.display_name
)
SELECT rank() OVER (ORDER BY score DESC, solved DESC) AS rank, display_name, score, solved
FROM scores
ORDER BY score DESC, solved DESC, display_name COLLATE "C", account_id COLLATE "C"
LIMIT $2 OFFSET $1"#;

const RANKING_PREFERENCES_SQL: &str =
    "SELECT display_name FROM public.codenexus_v2_practice_ranking_names WHERE account_id=$1";

#[derive(Debug, Serialize)]
pub struct PracticeRankingEntry {
    pub rank: i64,
    pub display_name: String,
    pub score: i64,
    pub solved: i64,
}

#[derive(Debug, Serialize)]
pub struct PracticeRankingPage {
    pub entries: Vec<PracticeRankingEntry>,
    pub next_offset: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct RankingPreferences {
    pub display_name: Option<String>,
}

impl Store {
    pub fn practice_rankings(&mut self, offset: i64, limit: u16) -> Result<PracticeRankingPage> {
        if !(0..=i64::MAX - 100).contains(&offset) || !(1..=100).contains(&limit) {
            return Err("invalid practice rankings page".into());
        }
        let stmt = self.prepare_cached(StmtKey::PracticeRankings, PRACTICE_RANKINGS_SQL)?;
        let rows = self
            .client
            .query(&stmt, &[&offset, &(i64::from(limit) + 1)])?;
        let next_offset = (rows.len() > usize::from(limit)).then_some(offset + i64::from(limit));
        let entries = rows
            .iter()
            .take(usize::from(limit))
            .map(|row| PracticeRankingEntry {
                rank: row.get("rank"),
                display_name: row.get("display_name"),
                score: row.get("score"),
                solved: row.get("solved"),
            })
            .collect();
        Ok(PracticeRankingPage {
            entries,
            next_offset,
        })
    }

    pub fn ranking_preferences(&mut self, viewer: &Principal) -> Result<RankingPreferences> {
        let stmt = self.prepare_cached(StmtKey::RankingPreferences, RANKING_PREFERENCES_SQL)?;
        let display_name = self
            .client
            .query_opt(&stmt, &[&viewer.id()])?
            .map(|row| row.get("display_name"));
        Ok(RankingPreferences { display_name })
    }

    /// Trim outer whitespace and return None for an invalid nickname.
    pub fn set_ranking_display_name(
        &mut self,
        viewer: &Principal,
        display_name: Option<&str>,
    ) -> Result<Option<RankingPreferences>> {
        let display_name = display_name.map(str::trim);
        if let Some(name) = display_name {
            if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
                return Ok(None);
            }
            self.client.execute(
                "INSERT INTO public.codenexus_v2_practice_ranking_names(account_id,display_name)
                 VALUES ($1,$2) ON CONFLICT(account_id)
                 DO UPDATE SET display_name=EXCLUDED.display_name",
                &[&viewer.id(), &name],
            )?;
        } else {
            self.client.execute(
                "DELETE FROM public.codenexus_v2_practice_ranking_names WHERE account_id=$1",
                &[&viewer.id()],
            )?;
        }
        Ok(Some(RankingPreferences {
            display_name: display_name.map(str::to_owned),
        }))
    }
}
