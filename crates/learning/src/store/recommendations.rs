use std::collections::{HashMap, HashSet};

use serde::Serialize;

use codenexus_core::{identity::Principal, runtime::Result};

use super::LearningStore;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProblemRecommendation {
    pub problem_id: String,
    pub title: String,
    pub difficulty: String,
    pub tags: Vec<String>,
    pub pass_rate_bp: u16,
    pub target_tag: String,
    pub target_tag_score: u8,
    pub in_wrong_book: bool,
    pub priority_score: u16,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RecommendationsResponse {
    pub comfort_difficulty: String,
    pub stretch_difficulty: String,
    pub weak_tags: Vec<String>,
    pub recommendations: Vec<ProblemRecommendation>,
}

fn difficulty_rank(diff: &str) -> i8 {
    match diff {
        "introductory" => 0,
        "basic" => 1,
        "intermediate" => 2,
        "advanced" => 3,
        "challenge" => 4,
        "elite" => 5,
        "extreme" => 6,
        _ => 1,
    }
}

fn difficulty_from_rank(rank: i8) -> &'static str {
    match rank.clamp(0, 6) {
        0 => "introductory",
        1 => "basic",
        2 => "intermediate",
        3 => "advanced",
        4 => "challenge",
        5 => "elite",
        _ => "extreme",
    }
}

impl LearningStore {
    pub fn recommend_next_problems(
        &mut self,
        actor: &Principal,
        limit: usize,
    ) -> Result<RecommendationsResponse> {
        let limit = limit.clamp(1, 20);
        self.sync_wrong_book_from_submissions(actor.id())?;
        let mastery = self.knowledge_mastery_for_account(actor.id())?;

        let mut tag_score: HashMap<String, u8> = HashMap::new();
        let mut weak_candidates: Vec<(u8, bool, String)> = Vec::new();
        for item in &mastery.tags {
            tag_score.insert(item.tag.clone(), item.score);
            if item.score < 75 {
                weak_candidates.push((item.score, item.attempted_count > 0, item.tag.clone()));
            }
        }
        weak_candidates.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| a.2.cmp(&b.2))
        });
        let weak_tags: Vec<String> = weak_candidates
            .iter()
            .take(5)
            .map(|(_, _, t)| t.clone())
            .collect();

        let wb_rows = self.client.query(
            "SELECT wb.problem_id, COALESCE(c.tags, ARRAY[]::text[])
             FROM public.codenexus_v2_wrong_book wb
             LEFT JOIN public.codenexus_v2_learning_proj_visible_catalog c ON c.problem_id = wb.problem_id
             WHERE wb.account_id = $1 AND wb.mastered_at IS NULL AND wb.dismissed_at IS NULL
               AND (wb.fail_count > 0 OR wb.user_managed)",
            &[&actor.id()],
        )?;
        let mut wb_problem_ids: HashSet<String> = HashSet::new();
        let mut wb_tags: HashSet<String> = HashSet::new();
        for r in wb_rows {
            wb_problem_ids.insert(r.get(0));
            for t in r.get::<_, Vec<String>>(1) {
                let t = t.trim();
                if !t.is_empty() {
                    wb_tags.insert(t.to_owned());
                }
            }
        }

        let rows = self.client.query(
            "WITH my_solved AS (
                 SELECT DISTINCT s.problem_id
                 FROM public.codenexus_v2_learning_proj_submissions s
                 JOIN public.codenexus_v2_learning_proj_results t ON t.submission_id = s.id
                 WHERE s.learner_id = $1 AND s.class_id IS NULL AND s.contest_id IS NULL
                   AND t.result = '\"accepted\"'::jsonb
                 UNION
                 SELECT DISTINCT problem_id
                 FROM public.codenexus_v2_learning_proj_legacy_receipts
                 WHERE owner = $1 AND confirmed_public_ac
             ),
             global_stats AS (
                 SELECT s.problem_id,
                        count(*)::bigint AS total_subs,
                        count(*) FILTER (WHERE t.result = '\"accepted\"'::jsonb)::bigint AS ac_subs
                 FROM public.codenexus_v2_learning_proj_submissions s
                 JOIN public.codenexus_v2_learning_proj_results t ON t.submission_id = s.id
                 WHERE s.class_id IS NULL AND s.contest_id IS NULL
                   AND t.result IS NOT NULL AND t.result <> '\"system_error\"'::jsonb
                 GROUP BY s.problem_id
             )
             SELECT c.problem_id, c.title, c.difficulty, c.tags,
                    (ms.problem_id IS NOT NULL) AS solved,
                    COALESCE(gs.total_subs, 0), COALESCE(gs.ac_subs, 0)
             FROM public.codenexus_v2_learning_proj_visible_catalog c
             LEFT JOIN my_solved ms ON ms.problem_id = c.problem_id
             LEFT JOIN global_stats gs ON gs.problem_id = c.problem_id
             ORDER BY c.problem_id COLLATE \"C\" ASC",
            &[&actor.id()],
        )?;

        let mut solved_ranks: Vec<i8> = Vec::new();
        struct Candidate {
            problem_id: String,
            title: String,
            difficulty: String,
            tags: Vec<String>,
            pass_rate_bp: u16,
        }
        let mut unsolved = Vec::new();
        for row in rows {
            let difficulty: String = row.get(2);
            let solved: bool = row.get(4);
            if solved {
                solved_ranks.push(difficulty_rank(&difficulty));
                continue;
            }
            let total: i64 = row.get(5);
            let ac: i64 = row.get(6);
            let pass_rate_bp = if total > 0 {
                u16::try_from(((ac * 10_000) / total).clamp(0, 10_000)).unwrap_or(5000)
            } else {
                5000
            };
            unsolved.push(Candidate {
                problem_id: row.get(0),
                title: row.get(1),
                difficulty,
                tags: row.get(3),
                pass_rate_bp,
            });
        }

        solved_ranks.sort_unstable();
        let comfort_rank = if solved_ranks.is_empty() {
            0
        } else {
            solved_ranks[(solved_ranks.len() * 65) / 100]
        };
        let stretch_rank = (comfort_rank + 1).min(6);

        let mut scored: Vec<ProblemRecommendation> = Vec::with_capacity(unsolved.len());
        for cand in unsolved {
            let mut best_tag = cand
                .tags
                .first()
                .cloned()
                .unwrap_or_else(|| "综合".to_owned());
            let mut best_tag_score = 100u8;
            let mut has_wb_tag = false;
            for tag in &cand.tags {
                let s = tag_score.get(tag).copied().unwrap_or(0);
                if s < best_tag_score {
                    best_tag_score = s;
                    best_tag = tag.clone();
                }
                if wb_tags.contains(tag) {
                    has_wb_tag = true;
                }
            }
            if cand.tags.is_empty() {
                best_tag_score = 0;
            }
            let in_wb = wb_problem_ids.contains(&cand.problem_id);
            let d_rank = difficulty_rank(&cand.difficulty);

            let gap_pts = ((100.0 - f64::from(best_tag_score)) / 100.0) * 45.0;
            let wb_pts = if in_wb {
                30.0
            } else if has_wb_tag {
                20.0
            } else {
                0.0
            };
            let diff_pts = if d_rank == stretch_rank {
                20.0
            } else if d_rank == comfort_rank {
                15.0
            } else if (d_rank - stretch_rank).abs() == 1 {
                10.0
            } else {
                3.0
            };
            let pass_pts = (f64::from(cand.pass_rate_bp) / 10_000.0) * 10.0;
            let total_score = (gap_pts + wb_pts + diff_pts + pass_pts).round() as u16;

            let reason = if in_wb {
                format!(
                    "错题本待复习题，知识点「{}」当前掌握度 {}%，建议优先攻克。",
                    best_tag, best_tag_score
                )
            } else if has_wb_tag {
                format!(
                    "关联错题薄弱知识点「{}」（掌握度 {}%），适合同专题巩固。",
                    best_tag, best_tag_score
                )
            } else if d_rank == stretch_rank {
                format!(
                    "知识点「{}」掌握度 {}%，难度略高于当前舒适区（+1 档），推荐作为下一题突破。",
                    best_tag, best_tag_score
                )
            } else {
                format!(
                    "知识点「{}」掌握度 {}%，匹配当前能力区间。",
                    best_tag, best_tag_score
                )
            };

            scored.push(ProblemRecommendation {
                problem_id: cand.problem_id,
                title: cand.title,
                difficulty: cand.difficulty,
                tags: cand.tags,
                pass_rate_bp: cand.pass_rate_bp,
                target_tag: best_tag,
                target_tag_score: best_tag_score,
                in_wrong_book: in_wb,
                priority_score: total_score.min(100),
                reason,
            });
        }

        scored.sort_by(|a, b| {
            b.priority_score
                .cmp(&a.priority_score)
                .then_with(|| b.pass_rate_bp.cmp(&a.pass_rate_bp))
                .then_with(|| a.problem_id.cmp(&b.problem_id))
        });
        scored.truncate(limit);

        Ok(RecommendationsResponse {
            comfort_difficulty: difficulty_from_rank(comfort_rank).to_owned(),
            stretch_difficulty: difficulty_from_rank(stretch_rank).to_owned(),
            weak_tags,
            recommendations: scored,
        })
    }
}
