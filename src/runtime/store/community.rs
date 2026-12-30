//! Read-only public activity & profile views served by Core (even during Community outages).
//! All problem discussion writes live exclusively in `codenexus-community`.

use serde::Serialize;
use serde_json::Value;

use super::{Result, RunResult, Store};

#[derive(Debug, Clone, Serialize)]
pub struct RecentPublicSubmission {
    pub submission_id: String,
    pub learner_id: String,
    pub display_name: String,
    pub problem_id: String,
    pub problem_title: String,
    pub language: String,
    pub state: String,
    pub result: Option<RunResult>,
    pub score_basis_points: Option<u16>,
    pub elapsed_ms: Option<u32>,
    pub learner_wall_ms: Option<u32>,
    pub peak_memory_bytes: Option<u64>,
    pub received_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActivityDay {
    pub date: String,
    pub submissions: i64,
    pub accepted: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicUserProfile {
    pub user_id: String,
    pub display_name: String,
    pub role: String,
    pub practice_score: i64,
    pub level: usize,
    pub level_name: String,
    pub public_solved: i64,
    pub solved_by_difficulty: std::collections::BTreeMap<String, i64>,
    pub contest_rating: Option<i32>,
    pub contest_max_rating: Option<i32>,
    pub contests_rated: i32,
    pub contest_tier_id: Option<&'static str>,
    pub contest_tier: Option<String>,
    pub activity_days: Vec<ActivityDay>,
    pub recent_submissions: Vec<RecentPublicSubmission>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicFeedError {
    InvalidInput,
}

impl std::fmt::Display for PublicFeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for PublicFeedError {}

fn case_maxima(details: Option<Value>) -> (Option<u32>, Option<u32>, Option<u64>) {
    let Some(cases) = details.as_ref().and_then(|d| d.get("cases")?.as_array()) else {
        return (None, None, None);
    };
    let max = |key: &str| cases.iter().filter_map(|c| c.get(key)?.as_u64()).max();
    let millis = |v| u32::try_from(v).unwrap_or(u32::MAX);
    (
        max("elapsed_ms").map(millis),
        max("learner_wall_ms").map(millis),
        max("peak_memory_bytes"),
    )
}

impl Store {
    /// Recent public practice submissions feed (strictly excluding contests, assignments, and source code).
    pub fn recent_public_submissions(
        &mut self,
        problem_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<RecentPublicSubmission>> {
        let clamped = limit.clamp(1, 100);
        let clean_problem = problem_id.map(str::trim).filter(|s| !s.is_empty());
        if clean_problem.is_some_and(|p| p.len() > 256 || p.contains('\0')) {
            return Err(PublicFeedError::InvalidInput.into());
        }
        let rows = self.client.query(
            "SELECT s.id,
                    s.learner_id,
                    COALESCE(NULLIF(rn.display_name, ''), s.learner_id) AS display_name,
                    s.problem_id,
                    COALESCE(cat.title, s.problem_id) AS problem_title,
                    s.language,
                    CASE WHEN t.result IS NOT NULL THEN 'finished'
                         WHEN t.lease_until > statement_timestamp() THEN 'running'
                         ELSE 'queued' END AS state,
                    t.result,
                    CASE WHEN t.result IS NULL OR t.result = '\"system_error\"'::jsonb THEN NULL
                         WHEN t.result = '\"accepted\"'::jsonb THEN 10000
                         ELSE COALESCE(t.partial_score, 0) END AS score_bp,
                    d.details,
                    s.received_at
             FROM public.codenexus_v2_submissions s
             JOIN LATERAL (
                 SELECT attempt, lease_until, result, partial_score FROM public.codenexus_v2_tasks
                 WHERE s.language = 'python3' AND submission_id = s.id
                 UNION ALL
                 SELECT attempt, lease_until, result, partial_score FROM public.codenexus_v2_cpp_tasks
                 WHERE s.language <> 'python3' AND submission_id = s.id
                 LIMIT 1
             ) t ON true
             JOIN public.codenexus_v2_visible_catalog cat ON cat.problem_id = s.problem_id
             LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = s.learner_id
             LEFT JOIN public.codenexus_v2_judge_details d
               ON d.submission_id = s.id AND d.attempt = t.attempt
             WHERE s.contest_id IS NULL
               AND s.class_id IS NULL
               AND ($1::text IS NULL OR lower(s.problem_id) = lower($1))
             ORDER BY s.received_at DESC, s.id DESC
             LIMIT $2",
            &[&clean_problem, &clamped],
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let result = r
                .try_get::<_, Option<Value>>(7)?
                .map(serde_json::from_value)
                .transpose()?;
            let score_basis_points = r
                .try_get::<_, Option<i32>>(8)?
                .map(u16::try_from)
                .transpose()?;
            let (elapsed_ms, learner_wall_ms, peak_memory_bytes) =
                case_maxima(r.try_get::<_, Option<Value>>(9)?);
            let full_id: String = r.get(0);
            out.push(RecentPublicSubmission {
                submission_id: full_id.chars().take(16).collect(),
                learner_id: r.get(1),
                display_name: r.get(2),
                problem_id: r.get(3),
                problem_title: r.get(4),
                language: r.get(5),
                state: r.get(6),
                result,
                score_basis_points,
                elapsed_ms,
                learner_wall_ms,
                peak_memory_bytes,
                received_at: r.get(10),
            });
        }
        Ok(out)
    }

    /// Public daily activity heatmap for the past `days` days (public practice submissions only).
    pub fn user_activity_heatmap(&mut self, user_id: &str, days: i32) -> Result<Vec<ActivityDay>> {
        let user_id = user_id.trim();
        if user_id.is_empty() || user_id.len() > 256 || user_id.contains('\0') {
            return Ok(Vec::new());
        }
        let days = days.clamp(7, 366);
        let rows = self.client.query(
            "SELECT to_char(to_timestamp(s.received_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD') AS day,
                    count(*) AS submissions,
                    count(*) FILTER (WHERE t.result = '\"accepted\"'::jsonb) AS accepted
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.learner_id = $1
               AND s.class_id IS NULL
               AND s.contest_id IS NULL
               AND s.received_at >= floor(extract(epoch FROM (statement_timestamp() - ($2::integer * INTERVAL '1 day'))))::bigint
             GROUP BY 1
             ORDER BY 1 ASC",
            &[&user_id, &days],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| ActivityDay {
                date: r.get(0),
                submissions: r.get(1),
                accepted: r.get(2),
            })
            .collect())
    }

    /// Sanitized public user profile (no private source, homework, or in-progress contest data).
    pub fn public_user_profile(&mut self, user_id: &str) -> Result<Option<PublicUserProfile>> {
        let user_id = user_id.trim();
        if user_id.is_empty() || user_id.len() > 256 || user_id.contains('\0') {
            return Ok(None);
        }
        let Some(acct) = self.client.query_opt(
            "SELECT a.id, a.role, COALESCE(NULLIF(rn.display_name, ''), a.id) AS display_name
             FROM public.codenexus_v2_accounts a
             LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = a.id
             WHERE a.id = $1 AND a.enabled",
            &[&user_id],
        )?
        else {
            return Ok(None);
        };
        let resolved_id: String = acct.get(0);
        let role: String = acct.get(1);
        let display_name: String = acct.get(2);

        let diff_rows = self.client.query(
            "SELECT c.difficulty, count(*) FROM (
                 SELECT DISTINCT e.problem_id FROM public.codenexus_v2_practice_evidence e
                 WHERE e.owner = $1 AND e.solved
             ) solved
             JOIN public.codenexus_v2_visible_catalog c USING (problem_id)
             GROUP BY c.difficulty",
            &[&resolved_id],
        )?;
        let mut solved_by_difficulty = std::collections::BTreeMap::new();
        let mut public_solved: i64 = 0;
        for row in diff_rows {
            let d: String = row.get(0);
            let cnt: i64 = row.get(1);
            public_solved += cnt;
            solved_by_difficulty.insert(d, cnt);
        }
        let score_u64 =
            crate::progression::practice_score_from_difficulty_keys(&solved_by_difficulty);
        let lvl_idx = match score_u64 {
            0..20 => 1,
            20..100 => 2,
            100..300 => 3,
            300..800 => 4,
            800..2000 => 5,
            _ => 6,
        };
        let lvl = crate::progression::user_level(usize::try_from(score_u64).unwrap_or(usize::MAX));

        let rating_row = self.client.query_opt(
            "SELECT rating, max_rating, contests_rated FROM public.codenexus_v2_contest_ratings WHERE account_id = $1",
            &[&resolved_id],
        )?;
        let (contest_rating, contest_max_rating, contests_rated, contest_tier) = match rating_row {
            Some(r) if r.get::<_, i32>(2) > 0 => {
                let rating: i32 = r.get(0);
                let max_rating: i32 = r.get(1);
                let count: i32 = r.get(2);
                let tier = crate::contest_rating::contest_tier(rating);
                (Some(rating), Some(max_rating), count, Some(tier))
            }
            _ => (None, None, 0, None),
        };

        let activity_days = self.user_activity_heatmap(&resolved_id, 182)?;

        let recent_rows = self.client.query(
            "SELECT s.id,
                    s.learner_id,
                    COALESCE(NULLIF(rn.display_name, ''), s.learner_id) AS display_name,
                    s.problem_id,
                    COALESCE(cat.title, s.problem_id) AS problem_title,
                    s.language,
                    CASE WHEN t.result IS NOT NULL THEN 'finished'
                         WHEN t.lease_until > statement_timestamp() THEN 'running'
                         ELSE 'queued' END AS state,
                    t.result,
                    CASE WHEN t.result IS NULL OR t.result = '\"system_error\"'::jsonb THEN NULL
                         WHEN t.result = '\"accepted\"'::jsonb THEN 10000
                         ELSE COALESCE(t.partial_score, 0) END AS score_bp,
                    d.details,
                    s.received_at
             FROM public.codenexus_v2_submissions s
             JOIN LATERAL (
                 SELECT attempt, lease_until, result, partial_score FROM public.codenexus_v2_tasks
                 WHERE s.language = 'python3' AND submission_id = s.id
                 UNION ALL
                 SELECT attempt, lease_until, result, partial_score FROM public.codenexus_v2_cpp_tasks
                 WHERE s.language <> 'python3' AND submission_id = s.id
                 LIMIT 1
             ) t ON true
             JOIN public.codenexus_v2_visible_catalog cat ON cat.problem_id = s.problem_id
             LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = s.learner_id
             LEFT JOIN public.codenexus_v2_judge_details d
               ON d.submission_id = s.id AND d.attempt = t.attempt
             WHERE s.learner_id = $1 AND s.contest_id IS NULL AND s.class_id IS NULL
             ORDER BY s.received_at DESC, s.id DESC
             LIMIT 15",
            &[&resolved_id],
        )?;
        let mut recent_submissions = Vec::with_capacity(recent_rows.len());
        for r in recent_rows {
            let result = r
                .try_get::<_, Option<Value>>(7)?
                .map(serde_json::from_value)
                .transpose()?;
            let score_basis_points = r
                .try_get::<_, Option<i32>>(8)?
                .map(u16::try_from)
                .transpose()?;
            let (elapsed_ms, learner_wall_ms, peak_memory_bytes) =
                case_maxima(r.try_get::<_, Option<Value>>(9)?);
            let full_id: String = r.get(0);
            recent_submissions.push(RecentPublicSubmission {
                submission_id: full_id.chars().take(16).collect(),
                learner_id: r.get(1),
                display_name: r.get(2),
                problem_id: r.get(3),
                problem_title: r.get(4),
                language: r.get(5),
                state: r.get(6),
                result,
                score_basis_points,
                elapsed_ms,
                learner_wall_ms,
                peak_memory_bytes,
                received_at: r.get(10),
            });
        }

        Ok(Some(PublicUserProfile {
            user_id: resolved_id,
            display_name,
            role,
            practice_score: i64::try_from(score_u64).unwrap_or(i64::MAX),
            level: lvl_idx,
            level_name: lvl.name.to_owned(),
            public_solved,
            solved_by_difficulty,
            contest_rating,
            contest_max_rating,
            contests_rated,
            contest_tier_id: contest_tier.map(|t| t.id),
            contest_tier: contest_tier.map(|t| t.name.to_owned()),
            activity_days,
            recent_submissions,
        }))
    }
}
