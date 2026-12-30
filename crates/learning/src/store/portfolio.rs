use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use serde_json::Value;

use codenexus_core::{
    contest_rating::contest_tier,
    identity::{Principal, Role},
    progression::{user_level, Difficulty},
    runtime::{store::IntelligenceError, Result},
};

use super::{LearningStore, TagMasteryItem};

#[derive(Debug, Clone, Serialize)]
pub struct PortfolioProfile {
    pub account_id: String,
    pub display_name: String,
    pub role: String,
    pub level_name: String,
    pub practice_score: u64,
    pub public_solved: usize,
    pub contest_rating: Option<i32>,
    pub contest_max_rating: Option<i32>,
    pub contests_rated: i32,
    pub contest_tier_id: Option<&'static str>,
    pub contest_tier: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PortfolioMetrics {
    pub total_public_submissions: usize,
    pub accepted_public_submissions: usize,
    pub first_try_ac_rate_bp: u16,
    pub first_try_solved_count: usize,
    pub solved_with_attempts_count: usize,
    pub active_days_180: usize,
    pub wrong_book_active: usize,
    pub wrong_book_mastered: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanguageUsageItem {
    pub language: String,
    pub submissions: usize,
    pub accepted: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonthlyGrowthPoint {
    pub month: String,
    pub public_submissions: usize,
    pub newly_solved: usize,
    pub points_earned: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contest_rating_end: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignments_completed: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClassroomGrowthSummary {
    pub total_assignments: usize,
    pub submitted_assignments: usize,
    pub on_time_assignments: usize,
    pub on_time_rate_bp: u16,
    pub avg_score_bp: u16,
    pub revisions_requested: usize,
    pub revisions_approved: usize,
    pub revision_closure_rate_bp: u16,
    pub annotations_received: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct MasteryPortfolioSummary {
    pub overall_score: u8,
    pub attempted_tags: usize,
    pub mastered_tags: usize,
    pub strongest_tags: Vec<TagMasteryItem>,
    pub focus_tags: Vec<TagMasteryItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GrowthPortfolio {
    pub visibility: String,
    pub generated_at: i64,
    pub profile: PortfolioProfile,
    pub metrics: PortfolioMetrics,
    pub languages: Vec<LanguageUsageItem>,
    pub monthly_trend: Vec<MonthlyGrowthPoint>,
    pub mastery: MasteryPortfolioSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classroom: Option<ClassroomGrowthSummary>,
}

fn difficulty_points(diff: &str) -> u64 {
    Difficulty::from_key(diff).map_or(0, Difficulty::practice_points)
}

fn rate_bp(count: usize, total: usize, empty: u16) -> u16 {
    if total == 0 {
        return empty;
    }
    let bp = ((count as u128) * 10_000) / (total as u128);
    u16::try_from(bp.min(10_000)).unwrap_or(10_000)
}

fn epoch_to_year_month(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}")
}

impl LearningStore {
    pub fn user_growth_portfolio(
        &mut self,
        viewer: &Principal,
        target_user_id: &str,
    ) -> Result<GrowthPortfolio> {
        if target_user_id.is_empty() || target_user_id.contains('\0') {
            return Err(IntelligenceError::NotFound.into());
        }
        let Some(arow) = self.client.query_opt(
            "SELECT a.id, a.role, COALESCE(NULLIF(btrim(n.display_name), ''), a.id) AS display_name,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts
             FROM public.codenexus_v2_learning_proj_accounts a
             LEFT JOIN public.codenexus_v2_learning_proj_ranking_names n ON n.account_id = a.id
             WHERE a.id = $1 AND a.enabled",
            &[&target_user_id],
        )?
        else {
            return Err(IntelligenceError::NotFound.into());
        };
        let role: String = arow.get(1);
        let display_name: String = arow.get(2);
        let now_ts: i64 = arow.get(3);

        let mut is_instructor = false;
        if viewer.role() == Role::Teacher && viewer.id() != target_user_id {
            let teaches_assignment: bool = self
                .client
                .query_one(
                    "SELECT EXISTS (
                         SELECT 1 FROM public.codenexus_v2_learning_proj_assignments
                         WHERE $1 = ANY(teachers) AND $2 = ANY(students)
                     )",
                    &[&viewer.id(), &target_user_id],
                )?
                .get(0);
            if teaches_assignment {
                is_instructor = true;
            } else {
                is_instructor = self
                    .client
                    .query_one(
                        "SELECT EXISTS (
                             SELECT 1
                             FROM public.codenexus_v2_learning_proj_school_rosters r
                             CROSS JOIN LATERAL jsonb_array_elements(r.classes) c(members)
                             WHERE r.classes @> jsonb_build_array(jsonb_build_array(jsonb_build_array($1::text)))
                               AND (c.members->2) ? $1
                               AND (c.members->1) ? $2
                         )",
                        &[&viewer.id(), &target_user_id],
                    )?
                    .get(0);
            }
        }
        let full_visibility = viewer.id() == target_user_id || is_instructor;

        let sub_rows = self.client.query(
            "SELECT s.problem_id, s.language, s.received_at, t.result,
                    COALESCE(c.difficulty, 'unrated') AS difficulty
             FROM public.codenexus_v2_learning_proj_submissions s
             JOIN public.codenexus_v2_learning_proj_results t ON t.submission_id = s.id
             INNER JOIN public.codenexus_v2_learning_proj_visible_catalog c ON c.problem_id = s.problem_id
             WHERE s.learner_id = $1
               AND s.class_id IS NULL AND s.contest_id IS NULL
               AND t.result IS NOT NULL AND t.result <> '\"system_error\"'::jsonb
             ORDER BY s.received_at ASC, s.id COLLATE \"C\" ASC",
            &[&target_user_id],
        )?;

        let mut total_public_submissions = 0usize;
        let mut accepted_public_submissions = 0usize;
        let mut lang_counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut active_days: BTreeSet<i64> = BTreeSet::new();
        let cutoff_180 = now_ts - 180 * 86_400;

        let mut attempts_before_ac: HashMap<String, usize> = HashMap::new();
        let mut solved_problems: HashMap<String, (String, u64, bool)> = HashMap::new();
        let mut monthly_subs: BTreeMap<String, usize> = BTreeMap::new();
        let mut monthly_solved: BTreeMap<String, (usize, u64)> = BTreeMap::new();

        for row in &sub_rows {
            let pid: String = row.get(0);
            let lang: String = row.get(1);
            let received_at: i64 = row.get(2);
            let res_val: Value = row.get(3);
            let verdict = res_val.as_str().unwrap_or("wrong_answer");
            let difficulty: String = row.get(4);
            let is_ac = verdict == "accepted";

            total_public_submissions += 1;
            if is_ac {
                accepted_public_submissions += 1;
            }
            let lc = lang_counts.entry(lang).or_insert((0, 0));
            lc.0 += 1;
            if is_ac {
                lc.1 += 1;
            }
            if received_at >= cutoff_180 {
                active_days.insert(received_at.div_euclid(86_400));
            }
            let ym = epoch_to_year_month(received_at);
            *monthly_subs.entry(ym.clone()).or_insert(0) += 1;

            if let std::collections::hash_map::Entry::Vacant(e) = solved_problems.entry(pid) {
                let prev_attempts = attempts_before_ac.entry(e.key().clone()).or_insert(0);
                if is_ac {
                    let first_try = *prev_attempts == 0;
                    let pts = difficulty_points(&difficulty);
                    e.insert((ym.clone(), pts, first_try));
                    let ms = monthly_solved.entry(ym).or_insert((0, 0));
                    ms.0 += 1;
                    ms.1 += pts;
                } else {
                    *prev_attempts += 1;
                }
            }
        }

        let legacy_rows = self.client.query(
            "SELECT DISTINCT r.problem_id, COALESCE(c.difficulty, 'unrated')
             FROM public.codenexus_v2_learning_proj_legacy_receipts r
             INNER JOIN public.codenexus_v2_learning_proj_visible_catalog c ON c.problem_id = r.problem_id
             WHERE r.owner = $1 AND r.confirmed_public_ac",
            &[&target_user_id],
        )?;
        let mut practice_score: u64 = solved_problems.values().map(|(_, p, _)| *p).sum();
        let mut public_solved = solved_problems.len();
        for lr in legacy_rows {
            let pid: String = lr.get(0);
            if !solved_problems.contains_key(&pid) {
                public_solved += 1;
                practice_score += difficulty_points(&lr.get::<_, String>(1));
            }
        }

        let solved_with_attempts_count = solved_problems.len();
        let first_try_solved_count = solved_problems.values().filter(|(_, _, ft)| *ft).count();
        let first_try_ac_rate_bp = rate_bp(first_try_solved_count, solved_with_attempts_count, 0);

        let (wrong_book_active, wrong_book_mastered) = if full_visibility {
            self.sync_wrong_book_from_submissions(target_user_id)?;
            let wb_stats = self.client.query_one(
                "SELECT count(*) FILTER (WHERE mastered_at IS NULL AND dismissed_at IS NULL)::bigint,
                        count(*) FILTER (WHERE mastered_at IS NOT NULL)::bigint
                 FROM public.codenexus_v2_wrong_book
                 WHERE account_id = $1 AND (fail_count > 0 OR user_managed)",
                &[&target_user_id],
            )?;
            (
                usize::try_from(wb_stats.get::<_, i64>(0)).unwrap_or(0),
                usize::try_from(wb_stats.get::<_, i64>(1)).unwrap_or(0),
            )
        } else {
            (0, 0)
        };

        // Read settled contest ratings (Core owns rating settlement writes).
        let rating_row = self.client.query_opt(
            "SELECT rating, max_rating, contests_rated
             FROM public.codenexus_v2_learning_proj_contest_ratings WHERE account_id = $1",
            &[&target_user_id],
        )?;
        let (contest_rating, contest_max_rating, contests_rated, tier) =
            if let Some(rr) = rating_row {
                let r: i32 = rr.get(0);
                (Some(r), Some(rr.get(1)), rr.get(2), Some(contest_tier(r)))
            } else {
                (None, None, 0, None)
            };

        let elo_hist = self.client.query(
            "SELECT rating_after, settled_at
             FROM public.codenexus_v2_learning_proj_contest_rating_history
             WHERE account_id = $1
             ORDER BY settled_at ASC",
            &[&target_user_id],
        )?;
        let mut monthly_elo: BTreeMap<String, i32> = BTreeMap::new();
        for er in elo_hist {
            monthly_elo.insert(epoch_to_year_month(er.get(1)), er.get(0));
        }

        let mastery_report = self.knowledge_mastery_for_account(target_user_id)?;
        let strongest_tags: Vec<TagMasteryItem> = mastery_report
            .tags
            .iter()
            .filter(|t| t.attempted_count > 0)
            .take(5)
            .cloned()
            .collect();
        let mut focus_pool: Vec<TagMasteryItem> = mastery_report
            .tags
            .iter()
            .filter(|t| t.attempted_count > 0 && t.score < 80)
            .cloned()
            .collect();
        focus_pool.sort_by(|a, b| a.score.cmp(&b.score).then_with(|| a.tag.cmp(&b.tag)));
        focus_pool.truncate(5);

        let teacher_scope: Option<&str> = if viewer.id() == target_user_id {
            None
        } else {
            Some(viewer.id())
        };
        let mut monthly_assignments: BTreeMap<String, usize> = BTreeMap::new();
        let classroom = if full_visibility {
            let asgn_rows = self.client.query(
                "SELECT a.class_id, a.assignment_id,
                        GREATEST(a.deadline, COALESCE(ext.extended_deadline, a.deadline)) AS eff_deadline,
                        (SELECT min(s.received_at)
                         FROM public.codenexus_v2_learning_proj_submissions s
                         WHERE s.class_id = a.class_id AND s.assignment_id = a.assignment_id
                           AND s.learner_id = $1) AS first_sub_at,
                        (SELECT max(s.score_basis_points)::integer
                         FROM public.codenexus_v2_learning_proj_submissions s
                         WHERE s.class_id = a.class_id AND s.assignment_id = a.assignment_id
                           AND s.learner_id = $1 AND s.score_basis_points IS NOT NULL) AS best_bp
                 FROM public.codenexus_v2_learning_proj_assignments a
                 LEFT JOIN public.codenexus_v2_learning_proj_assignment_extensions ext
                   ON ext.class_id = a.class_id AND ext.assignment_id = a.assignment_id AND ext.learner_id = $1
                 WHERE $1 = ANY(a.students)
                   AND ($2::text IS NULL OR $2 = ANY(a.teachers))",
                &[&target_user_id, &teacher_scope],
            )?;
            let total_assignments = asgn_rows.len();
            let mut submitted_assignments = 0usize;
            let mut on_time_assignments = 0usize;
            let mut score_sum = 0i64;
            for r in &asgn_rows {
                let eff_deadline: i64 = r.get(2);
                let first_sub: Option<i64> = r.get(3);
                let best_bp: Option<i32> = r.get(4);
                if let Some(sub_at) = first_sub {
                    submitted_assignments += 1;
                    if sub_at <= eff_deadline {
                        on_time_assignments += 1;
                    }
                    *monthly_assignments
                        .entry(epoch_to_year_month(sub_at))
                        .or_insert(0) += 1;
                }
                score_sum += i64::from(best_bp.unwrap_or(0).clamp(0, 10_000));
            }
            let on_time_rate_bp = rate_bp(on_time_assignments, total_assignments, 0);
            let avg_score_bp = if submitted_assignments > 0 {
                u16::try_from((score_sum / submitted_assignments as i64).clamp(0, 10_000))
                    .unwrap_or(0)
            } else {
                0
            };
            let rev_row = self.client.query_one(
                "SELECT count(*)::bigint,
                        count(*) FILTER (WHERE r.status = 'approved')::bigint
                 FROM public.codenexus_v2_learning_proj_assignment_revisions r
                 JOIN public.codenexus_v2_learning_proj_assignments a
                   ON a.class_id = r.class_id AND a.assignment_id = r.assignment_id
                 WHERE r.learner_id = $1
                   AND ($2::text IS NULL OR $2 = ANY(a.teachers))",
                &[&target_user_id, &teacher_scope],
            )?;
            let revisions_requested = usize::try_from(rev_row.get::<_, i64>(0)).unwrap_or(0);
            let revisions_approved = usize::try_from(rev_row.get::<_, i64>(1)).unwrap_or(0);
            let revision_closure_rate_bp = rate_bp(revisions_approved, revisions_requested, 10_000);
            let annotations_received: i64 = self
                .client
                .query_one(
                    "SELECT count(*)::bigint
                     FROM public.codenexus_v2_learning_proj_code_annotations an
                     JOIN public.codenexus_v2_learning_proj_submissions s ON s.id = an.submission_id
                     JOIN public.codenexus_v2_learning_proj_assignments a
                       ON a.class_id = s.class_id AND a.assignment_id = s.assignment_id
                     WHERE s.learner_id = $1
                       AND ($2::text IS NULL OR $2 = ANY(a.teachers))",
                    &[&target_user_id, &teacher_scope],
                )?
                .get(0);

            Some(ClassroomGrowthSummary {
                total_assignments,
                submitted_assignments,
                on_time_assignments,
                on_time_rate_bp,
                avg_score_bp,
                revisions_requested,
                revisions_approved,
                revision_closure_rate_bp,
                annotations_received: usize::try_from(annotations_received).unwrap_or(0),
            })
        } else {
            None
        };

        let mut month_keys: BTreeSet<String> = BTreeSet::new();
        month_keys.extend(monthly_subs.keys().cloned());
        month_keys.extend(monthly_elo.keys().cloned());
        if full_visibility {
            month_keys.extend(monthly_assignments.keys().cloned());
        }
        if month_keys.is_empty() {
            month_keys.insert(epoch_to_year_month(now_ts));
        }
        let all_months: Vec<String> = month_keys.into_iter().collect();
        let start_idx = all_months.len().saturating_sub(12);
        let monthly_trend: Vec<MonthlyGrowthPoint> = all_months[start_idx..]
            .iter()
            .map(|ym| {
                let (solved, pts) = monthly_solved.get(ym).copied().unwrap_or((0, 0));
                MonthlyGrowthPoint {
                    month: ym.clone(),
                    public_submissions: monthly_subs.get(ym).copied().unwrap_or(0),
                    newly_solved: solved,
                    points_earned: pts,
                    contest_rating_end: monthly_elo.get(ym).copied(),
                    assignments_completed: if full_visibility {
                        Some(monthly_assignments.get(ym).copied().unwrap_or(0))
                    } else {
                        None
                    },
                }
            })
            .collect();

        let mut languages: Vec<LanguageUsageItem> = lang_counts
            .into_iter()
            .map(|(language, (submissions, accepted))| LanguageUsageItem {
                language,
                submissions,
                accepted,
            })
            .collect();
        languages.sort_by(|a, b| {
            b.submissions
                .cmp(&a.submissions)
                .then_with(|| a.language.cmp(&b.language))
        });

        let level_name = user_level(usize::try_from(practice_score).unwrap_or(usize::MAX)).name;

        Ok(GrowthPortfolio {
            visibility: if full_visibility {
                "full".to_owned()
            } else {
                "public".to_owned()
            },
            generated_at: now_ts,
            profile: PortfolioProfile {
                account_id: target_user_id.to_owned(),
                display_name,
                role,
                level_name: level_name.to_owned(),
                practice_score,
                public_solved,
                contest_rating,
                contest_max_rating,
                contests_rated,
                contest_tier_id: tier.map(|t| t.id),
                contest_tier: tier.map(|t| t.name.to_owned()),
            },
            metrics: PortfolioMetrics {
                total_public_submissions,
                accepted_public_submissions,
                first_try_ac_rate_bp,
                first_try_solved_count,
                solved_with_attempts_count,
                active_days_180: active_days.len(),
                wrong_book_active,
                wrong_book_mastered,
            },
            languages,
            monthly_trend,
            mastery: MasteryPortfolioSummary {
                overall_score: mastery_report.overall_score,
                attempted_tags: mastery_report.attempted_tags,
                mastered_tags: mastery_report.mastered_tags,
                strongest_tags,
                focus_tags: focus_pool,
            },
            classroom,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_epoch_seconds_to_year_month_accurately() {
        assert_eq!(epoch_to_year_month(0), "1970-01");
        assert_eq!(epoch_to_year_month(1_704_067_200), "2024-01");
        assert_eq!(epoch_to_year_month(1_767_139_200), "2025-12");
    }
}
