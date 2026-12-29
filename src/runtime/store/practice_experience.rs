//! Phase B (B1, B2, B4, B5): Automatic wrong book & spaced-repetition review plan,
//! cross-device cloud code drafts, custom code templates, and knowledge tag mastery.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Result, Store};
use crate::ide::Language;
use crate::identity::Principal;
use crate::progression::Difficulty;

const MAX_DRAFT_BYTES: usize = 64 * 1024;
const MAX_DRAFTS_PER_ACCOUNT: i64 = 200;
const MAX_TEMPLATE_BYTES: usize = 32 * 1024;
const MAX_TEMPLATES_PER_ACCOUNT: i64 = 50;
const MAX_TEMPLATE_NAME_CHARS: usize = 120;
const MAX_NOTES_CHARS: usize = 4000;
const MAX_SCOPE_KEY_BYTES: usize = 256;
const MAX_PROBLEM_ID_BYTES: usize = 256;

/// Spaced repetition intervals (in seconds) for review stages 0 -> 1 -> 2 -> 3 -> 4 (mastered).
const REVIEW_INTERVALS_SECS: [i64; 4] = [
    86_400,    // stage 0 -> 1: +1 day
    259_200,   // stage 1 -> 2: +3 days
    604_800,   // stage 2 -> 3: +7 days
    1_209_600, // stage 3 -> 4: +14 days
];

#[derive(Debug)]
pub enum PracticeExperienceError {
    NotFound,
    InvalidInput(&'static str),
    LimitExceeded(&'static str),
}

impl std::fmt::Display for PracticeExperienceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("not found"),
            Self::InvalidInput(code) | Self::LimitExceeded(code) => f.write_str(code),
        }
    }
}

impl std::error::Error for PracticeExperienceError {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WrongBookEntry {
    pub problem_id: String,
    pub title: String,
    pub difficulty: String,
    pub tags: Vec<String>,
    pub first_failed_at: i64,
    pub last_failed_at: i64,
    pub fail_count: i32,
    pub last_verdict: String,
    pub mastered_at: Option<i64>,
    pub next_review_at: Option<i64>,
    pub review_stage: i16,
    pub due_now: bool,
    pub solved_since_fail: bool,
    pub notes: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WrongBookSummary {
    pub total_active: usize,
    pub due_count: usize,
    pub mastered_count: usize,
    pub entries: Vec<WrongBookEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CloudCodeDraft {
    pub scope_key: String,
    pub problem_id: String,
    pub language: String,
    pub source: String,
    pub byte_len: usize,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CodeTemplate {
    pub id: i64,
    pub language: String,
    pub name: String,
    pub source: String,
    pub is_default: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TagMasteryItem {
    pub tag: String,
    pub score: u8,
    pub level: String,
    pub solved_count: usize,
    pub attempted_count: usize,
    pub catalog_count: usize,
    pub pass_rate_bp: u16,
    pub avg_attempts: f64,
    pub last_activity_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MasteryReport {
    pub overall_score: u8,
    pub total_tags: usize,
    pub attempted_tags: usize,
    pub mastered_tags: usize,
    pub solved_problems: usize,
    pub tags: Vec<TagMasteryItem>,
}

fn valid_language(lang: &str) -> bool {
    Language::from_id(lang).is_some()
}

fn valid_id(value: &str, max_bytes: usize) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && trimmed.len() <= max_bytes && !trimmed.contains('\0')
}

fn valid_source(source: &str, max_bytes: usize, allow_empty: bool) -> bool {
    if source.contains('\0') || source.len() > max_bytes {
        return false;
    }
    allow_empty || !source.is_empty()
}

pub fn advance_review_stage(current_stage: i16, now_secs: i64) -> (i16, Option<i64>, Option<i64>) {
    let clamped = current_stage.clamp(0, 4);
    if clamped >= 4 {
        (4, Some(now_secs), None)
    } else {
        let interval = REVIEW_INTERVALS_SECS[usize::try_from(clamped).unwrap_or(0)];
        let next_stage = clamped + 1;
        (next_stage, None, Some(now_secs + interval))
    }
}

fn difficulty_mastery_weight(key: &str) -> f64 {
    match Difficulty::from_key(key) {
        Some(Difficulty::Unrated) | None => 1.0,
        Some(Difficulty::Introductory) => 1.0,
        Some(Difficulty::Basic) => 2.0,
        Some(Difficulty::Intermediate) => 4.0,
        Some(Difficulty::Advanced) => 6.0,
        Some(Difficulty::Challenge) => 8.0,
        Some(Difficulty::Elite) => 10.0,
        Some(Difficulty::Extreme) => 12.0,
    }
}

pub fn compute_tag_mastery_score(
    solved_weight: f64,
    attempted_weight: f64,
    catalog_weight: f64,
    solved_count: usize,
    attempted_count: usize,
    pass_rate_bp: u16,
    days_since_activity: Option<i64>,
) -> (u8, &'static str) {
    if attempted_count == 0 {
        return (0, "weak");
    }
    let solve_ratio = (solved_weight / attempted_weight.max(1.0)).clamp(0.0, 1.0);
    let target_weight = catalog_weight.clamp(1.0, 12.0);
    let breadth = (solved_weight / target_weight).clamp(0.0, 1.0);
    let pass_ratio = (f64::from(pass_rate_bp) / 10_000.0).clamp(0.0, 1.0);
    let accuracy = (0.65 * solve_ratio + 0.35 * pass_ratio).clamp(0.0, 1.0);
    let recency = match days_since_activity {
        None => 0.90,
        Some(days) if days <= 30 => 1.0,
        Some(days) if days >= 180 => 0.85,
        Some(days) => 1.0 - 0.15 * ((days - 30) as f64 / 150.0),
    };
    let mut score = (100.0 * (0.60 * breadth + 0.40 * accuracy) * recency)
        .round()
        .clamp(0.0, 100.0) as u8;
    if solved_count == 0 {
        score = score.min(20);
    }
    let level = if score >= 80 {
        "mastered"
    } else if score >= 55 {
        "proficient"
    } else if score >= 25 {
        "developing"
    } else {
        "weak"
    };
    (score, level)
}

impl Store {
    // ── B1: Automatic Wrong Book & Review Plan ──────────────────────────────

    pub(super) fn sync_wrong_book_from_submissions(&mut self, account_id: &str) -> Result<i64> {
        let mut tx = self.client.transaction()?;
        // Rejudges can decrease counts. Take the snapshot only after any older
        // refresh of this learner has committed, including across gateways.
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended('wrong-book:' || $1::text, 0))",
            &[&account_id],
        )?;
        let now_row = tx.query_one(
            "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
            &[],
        )?;
        let now: i64 = now_row.get(0);

        tx.execute(
            "WITH failed AS (
                 SELECT s.problem_id,
                        min(s.received_at)::bigint AS first_failed_at,
                        max(s.received_at)::bigint AS last_failed_at,
                        count(*)::int AS fail_count,
                        (array_agg(trim(both '\"' from t.result::text) ORDER BY s.received_at DESC, s.id DESC))[1] AS last_verdict
                 FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_learning_results t ON t.submission_id = s.id
                 JOIN public.codenexus_v2_visible_catalog c ON c.problem_id = s.problem_id
                 WHERE s.learner_id = $1
                   AND s.class_id IS NULL
                   AND s.contest_id IS NULL
                   AND t.result IS NOT NULL
                   AND t.result NOT IN ('\"accepted\"'::jsonb, '\"system_error\"'::jsonb)
                 GROUP BY s.problem_id
             ), cleared AS (
                 UPDATE public.codenexus_v2_wrong_book wb
                 SET fail_count = 0, last_verdict = 'manual', updated_at = $2
                 WHERE wb.account_id = $1 AND wb.fail_count > 0
                   AND EXISTS (SELECT FROM public.codenexus_v2_visible_catalog c
                               WHERE c.problem_id = wb.problem_id)
                   AND NOT EXISTS (SELECT FROM failed f WHERE f.problem_id = wb.problem_id)
             )
             INSERT INTO public.codenexus_v2_wrong_book
                 (account_id, problem_id, first_failed_at, last_failed_at, fail_count,
                  last_verdict, next_review_at, review_stage, updated_at, user_managed)
             SELECT $1, f.problem_id, f.first_failed_at, f.last_failed_at, f.fail_count,
                    f.last_verdict, f.last_failed_at + 86400, 0, $2, false
             FROM failed f
             ON CONFLICT (account_id, problem_id) DO UPDATE
             SET first_failed_at = EXCLUDED.first_failed_at,
                 fail_count = EXCLUDED.fail_count,
                 last_verdict = EXCLUDED.last_verdict,
                 mastered_at = CASE
                     WHEN public.codenexus_v2_wrong_book.mastered_at IS NOT NULL
                          AND EXCLUDED.last_failed_at > public.codenexus_v2_wrong_book.mastered_at
                     THEN NULL
                     ELSE public.codenexus_v2_wrong_book.mastered_at
                 END,
                 dismissed_at = CASE
                     WHEN public.codenexus_v2_wrong_book.dismissed_at IS NOT NULL
                          AND EXCLUDED.last_failed_at > public.codenexus_v2_wrong_book.dismissed_at
                     THEN NULL
                     ELSE public.codenexus_v2_wrong_book.dismissed_at
                 END,
                 review_stage = CASE
                     WHEN (public.codenexus_v2_wrong_book.mastered_at IS NOT NULL
                           AND EXCLUDED.last_failed_at > public.codenexus_v2_wrong_book.mastered_at)
                       OR (public.codenexus_v2_wrong_book.dismissed_at IS NOT NULL
                           AND EXCLUDED.last_failed_at > public.codenexus_v2_wrong_book.dismissed_at)
                     THEN 0
                     ELSE public.codenexus_v2_wrong_book.review_stage
                 END,
                 next_review_at = CASE
                     WHEN NOT public.codenexus_v2_wrong_book.user_managed
                          AND public.codenexus_v2_wrong_book.fail_count = 0
                     THEN EXCLUDED.next_review_at
                     WHEN EXCLUDED.last_failed_at > public.codenexus_v2_wrong_book.mastered_at
                       OR EXCLUDED.last_failed_at > public.codenexus_v2_wrong_book.dismissed_at
                     THEN EXCLUDED.next_review_at
                     ELSE public.codenexus_v2_wrong_book.next_review_at
                 END,
                 last_failed_at = EXCLUDED.last_failed_at,
                 updated_at = $2
             WHERE (public.codenexus_v2_wrong_book.first_failed_at,
                    public.codenexus_v2_wrong_book.last_failed_at,
                    public.codenexus_v2_wrong_book.fail_count,
                    public.codenexus_v2_wrong_book.last_verdict)
                   IS DISTINCT FROM (EXCLUDED.first_failed_at, EXCLUDED.last_failed_at,
                                     EXCLUDED.fail_count, EXCLUDED.last_verdict)",
            &[&account_id, &now],
        )?;
        tx.commit()?;
        Ok(now)
    }

    pub fn list_wrong_book(
        &mut self,
        actor: &Principal,
        filter: Option<&str>,
    ) -> Result<WrongBookSummary> {
        let filter_mode = filter.unwrap_or("all").trim().to_ascii_lowercase();
        if !matches!(filter_mode.as_str(), "all" | "active" | "due" | "mastered") {
            return Err(PracticeExperienceError::InvalidInput("invalid_wrong_book_filter").into());
        }
        let now = self.sync_wrong_book_from_submissions(actor.id())?;
        let rows = self.client.query(
            "SELECT wb.problem_id, c.title, c.difficulty, c.tags,
                    wb.first_failed_at, wb.last_failed_at, wb.fail_count, wb.last_verdict,
                    wb.mastered_at, wb.next_review_at, wb.review_stage, wb.notes, wb.updated_at,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_submissions s
                        JOIN public.codenexus_v2_learning_results t ON t.submission_id = s.id
                        WHERE s.learner_id = wb.account_id
                          AND s.problem_id = wb.problem_id
                          AND s.class_id IS NULL
                          AND s.contest_id IS NULL
                          AND t.result = '\"accepted\"'::jsonb
                          AND s.received_at >= wb.last_failed_at
                    ) AS solved_since_fail
             FROM public.codenexus_v2_wrong_book wb
             JOIN public.codenexus_v2_visible_catalog c ON c.problem_id = wb.problem_id
             WHERE wb.account_id = $1 AND wb.dismissed_at IS NULL
               AND (wb.fail_count > 0 OR wb.user_managed)
             ORDER BY (wb.mastered_at IS NOT NULL) ASC,
                      COALESCE(wb.next_review_at, wb.last_failed_at) ASC,
                      wb.last_failed_at DESC,
                      wb.problem_id COLLATE \"C\" ASC",
            &[&actor.id()],
        )?;

        let mut total_active = 0usize;
        let mut due_count = 0usize;
        let mut mastered_count = 0usize;
        let mut entries = Vec::with_capacity(rows.len());

        for r in rows {
            let mastered_at: Option<i64> = r.get(8);
            let next_review_at: Option<i64> = r.get(9);
            let is_mastered = mastered_at.is_some();
            let due_now = !is_mastered && next_review_at.is_some_and(|t| t <= now);
            if is_mastered {
                mastered_count += 1;
            } else {
                total_active += 1;
                if due_now {
                    due_count += 1;
                }
            }
            let include = match filter_mode.as_str() {
                "active" => !is_mastered,
                "due" => due_now,
                "mastered" => is_mastered,
                _ => true,
            };
            if include {
                entries.push(WrongBookEntry {
                    problem_id: r.get(0),
                    title: r.get(1),
                    difficulty: r.get(2),
                    tags: r.get(3),
                    first_failed_at: r.get(4),
                    last_failed_at: r.get(5),
                    fail_count: r.get(6),
                    last_verdict: r.get(7),
                    mastered_at,
                    next_review_at,
                    review_stage: r.get(10),
                    due_now,
                    solved_since_fail: r.get(13),
                    notes: r.get(11),
                    updated_at: r.get(12),
                });
            }
        }

        Ok(WrongBookSummary {
            total_active,
            due_count,
            mastered_count,
            entries,
        })
    }

    pub fn update_wrong_book_entry(
        &mut self,
        actor: &Principal,
        problem_id: &str,
        notes: Option<&str>,
        action: Option<&str>,
    ) -> Result<WrongBookEntry> {
        if !valid_id(problem_id, MAX_PROBLEM_ID_BYTES) {
            return Err(PracticeExperienceError::InvalidInput("invalid_problem_id").into());
        }
        if let Some(n) = notes {
            if n.contains('\0') || n.chars().count() > MAX_NOTES_CHARS {
                return Err(
                    PracticeExperienceError::InvalidInput("invalid_wrong_book_notes").into(),
                );
            }
        }
        let act = action.map(|a| a.trim().to_ascii_lowercase());
        if let Some(ref a) = act {
            if !matches!(a.as_str(), "review" | "master" | "reopen" | "add") {
                return Err(
                    PracticeExperienceError::InvalidInput("invalid_wrong_book_action").into(),
                );
            }
        }

        let now = self.sync_wrong_book_from_submissions(actor.id())?;
        let mut tx = self.client.transaction()?;

        let cat_row = tx.query_opt(
            "SELECT title, difficulty, tags FROM public.codenexus_v2_visible_catalog WHERE problem_id = $1",
            &[&problem_id],
        )?;
        let Some(cat) = cat_row else {
            return Err(PracticeExperienceError::NotFound.into());
        };

        let existing = tx.query_opt(
            "SELECT first_failed_at, last_failed_at, fail_count, last_verdict,
                    mastered_at, next_review_at, review_stage, notes, dismissed_at
             FROM public.codenexus_v2_wrong_book
             WHERE account_id = $1 AND problem_id = $2
             FOR UPDATE",
            &[&actor.id(), &problem_id],
        )?;

        let (
            first_failed_at,
            last_failed_at,
            fail_count,
            last_verdict,
            mut mastered_at,
            mut next_review_at,
            mut review_stage,
            mut current_notes,
        ) = match existing {
            Some(row) => {
                let dismissed: Option<i64> = row.get(8);
                if dismissed.is_some()
                    && act.as_deref() != Some("add")
                    && act.as_deref() != Some("reopen")
                {
                    return Err(PracticeExperienceError::NotFound.into());
                }
                (
                    row.get::<_, i64>(0),
                    row.get::<_, i64>(1),
                    row.get::<_, i32>(2),
                    row.get::<_, String>(3),
                    row.get::<_, Option<i64>>(4),
                    row.get::<_, Option<i64>>(5),
                    row.get::<_, i16>(6),
                    row.get::<_, String>(7),
                )
            }
            None => (
                now,
                now,
                0_i32,
                "manual".to_owned(),
                None,
                Some(now + REVIEW_INTERVALS_SECS[0]),
                0_i16,
                String::new(),
            ),
        };

        if let Some(n) = notes {
            current_notes = n.trim().to_owned();
        }
        match act.as_deref() {
            Some("review") => {
                let (next_stage, next_mastered, next_due) = advance_review_stage(review_stage, now);
                review_stage = next_stage;
                mastered_at = next_mastered;
                next_review_at = next_due;
            }
            Some("master") => {
                review_stage = 4;
                mastered_at = Some(now);
                next_review_at = None;
            }
            Some("reopen") | Some("add") => {
                review_stage = 0;
                mastered_at = None;
                next_review_at = Some(now + REVIEW_INTERVALS_SECS[0]);
            }
            _ => {}
        }

        tx.execute(
            "INSERT INTO public.codenexus_v2_wrong_book
                 (account_id, problem_id, first_failed_at, last_failed_at, fail_count,
                  last_verdict, mastered_at, next_review_at, review_stage, notes, dismissed_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NULL, $11)
             ON CONFLICT (account_id, problem_id) DO UPDATE
             SET user_managed = true,
                 mastered_at = EXCLUDED.mastered_at,
                 next_review_at = EXCLUDED.next_review_at,
                 review_stage = EXCLUDED.review_stage,
                 notes = EXCLUDED.notes,
                 dismissed_at = NULL,
                 updated_at = EXCLUDED.updated_at",
            &[
                &actor.id(),
                &problem_id,
                &first_failed_at,
                &last_failed_at,
                &fail_count,
                &last_verdict,
                &mastered_at,
                &next_review_at,
                &review_stage,
                &current_notes,
                &now,
            ],
        )?;

        let solved_since_fail: bool = tx
            .query_one(
                "SELECT EXISTS (
                     SELECT 1 FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_learning_results t ON t.submission_id = s.id
                     WHERE s.learner_id = $1 AND s.problem_id = $2
                       AND s.class_id IS NULL AND s.contest_id IS NULL
                       AND t.result = '\"accepted\"'::jsonb
                       AND s.received_at >= $3
                 )",
                &[&actor.id(), &problem_id, &last_failed_at],
            )?
            .get(0);
        tx.commit()?;

        let due_now = mastered_at.is_none() && next_review_at.is_some_and(|t| t <= now);
        Ok(WrongBookEntry {
            problem_id: problem_id.to_owned(),
            title: cat.get(0),
            difficulty: cat.get(1),
            tags: cat.get(2),
            first_failed_at,
            last_failed_at,
            fail_count,
            last_verdict,
            mastered_at,
            next_review_at,
            review_stage,
            due_now,
            solved_since_fail,
            notes: current_notes,
            updated_at: now,
        })
    }

    pub fn delete_wrong_book_entry(&mut self, actor: &Principal, problem_id: &str) -> Result<bool> {
        if !valid_id(problem_id, MAX_PROBLEM_ID_BYTES) {
            return Err(PracticeExperienceError::InvalidInput("invalid_problem_id").into());
        }
        let updated = self.client.execute(
            "UPDATE public.codenexus_v2_wrong_book
             SET user_managed = true,
                 dismissed_at = floor(extract(epoch FROM statement_timestamp()))::bigint,
                 updated_at = floor(extract(epoch FROM statement_timestamp()))::bigint
             WHERE account_id = $1 AND problem_id = $2 AND dismissed_at IS NULL
               AND (fail_count > 0 OR user_managed)",
            &[&actor.id(), &problem_id],
        )?;
        Ok(updated > 0)
    }

    // ── B2: Cross-Device Cloud Code Drafts ──────────────────────────────────

    pub fn list_code_drafts(
        &mut self,
        actor: &Principal,
        scope_key: Option<&str>,
        problem_id: Option<&str>,
        language: Option<&str>,
    ) -> Result<Vec<CloudCodeDraft>> {
        if let Some(sk) = scope_key {
            if !valid_id(sk, MAX_SCOPE_KEY_BYTES) {
                return Err(PracticeExperienceError::InvalidInput("invalid_draft_scope").into());
            }
        }
        if let Some(pid) = problem_id {
            if !valid_id(pid, MAX_PROBLEM_ID_BYTES) {
                return Err(PracticeExperienceError::InvalidInput("invalid_problem_id").into());
            }
        }
        if let Some(lang) = language {
            if !valid_language(lang) {
                return Err(PracticeExperienceError::InvalidInput("invalid_language").into());
            }
        }
        let rows = self.client.query(
            "SELECT scope_key, problem_id, language, source, updated_at
             FROM public.codenexus_v2_code_drafts
             WHERE account_id = $1
               AND ($2::text IS NULL OR scope_key = $2)
               AND ($3::text IS NULL OR problem_id = $3)
               AND ($4::text IS NULL OR language = $4)
             ORDER BY updated_at DESC, problem_id COLLATE \"C\" ASC
             LIMIT $5",
            &[
                &actor.id(),
                &scope_key,
                &problem_id,
                &language,
                &MAX_DRAFTS_PER_ACCOUNT,
            ],
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let bytes: Vec<u8> = row.get(3);
            let byte_len = bytes.len();
            let source = String::from_utf8_lossy(&bytes).into_owned();
            out.push(CloudCodeDraft {
                scope_key: row.get(0),
                problem_id: row.get(1),
                language: row.get(2),
                source,
                byte_len,
                updated_at: row.get(4),
            });
        }
        Ok(out)
    }

    pub fn upsert_code_draft(
        &mut self,
        actor: &Principal,
        scope_key: &str,
        problem_id: &str,
        language: &str,
        source: &str,
    ) -> Result<CloudCodeDraft> {
        if !valid_id(scope_key, MAX_SCOPE_KEY_BYTES)
            || !valid_id(problem_id, MAX_PROBLEM_ID_BYTES)
            || !valid_language(language)
            || !valid_source(source, MAX_DRAFT_BYTES, true)
        {
            return Err(PracticeExperienceError::InvalidInput("invalid_code_draft").into());
        }
        let sk = scope_key.trim();
        let pid = problem_id.trim();
        let bytes = source.as_bytes();
        let mut tx = self.client.transaction()?;
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_code_drafts
                 (account_id, scope_key, problem_id, language, source, updated_at)
             VALUES ($1, $2, $3, $4, $5, floor(extract(epoch FROM statement_timestamp()))::bigint)
             ON CONFLICT (account_id, scope_key, problem_id, language) DO UPDATE
             SET source = EXCLUDED.source,
                 updated_at = EXCLUDED.updated_at
             RETURNING updated_at",
            &[&actor.id(), &sk, &pid, &language, &bytes],
        )?;
        let updated_at: i64 = row.get(0);
        // Keep storage strictly bounded to the 200 most recent drafts per user.
        tx.execute(
            "DELETE FROM public.codenexus_v2_code_drafts
             WHERE account_id = $1
               AND (scope_key, problem_id, language) NOT IN (
                   SELECT scope_key, problem_id, language
                   FROM public.codenexus_v2_code_drafts
                   WHERE account_id = $1
                   ORDER BY updated_at DESC, scope_key, problem_id, language
                   LIMIT $2
               )",
            &[&actor.id(), &MAX_DRAFTS_PER_ACCOUNT],
        )?;
        tx.commit()?;
        Ok(CloudCodeDraft {
            scope_key: sk.to_owned(),
            problem_id: pid.to_owned(),
            language: language.to_owned(),
            source: source.to_owned(),
            byte_len: bytes.len(),
            updated_at,
        })
    }

    pub fn delete_code_draft(
        &mut self,
        actor: &Principal,
        scope_key: &str,
        problem_id: &str,
        language: &str,
    ) -> Result<bool> {
        if !valid_id(scope_key, MAX_SCOPE_KEY_BYTES)
            || !valid_id(problem_id, MAX_PROBLEM_ID_BYTES)
            || !valid_language(language)
        {
            return Err(PracticeExperienceError::InvalidInput("invalid_code_draft").into());
        }
        let deleted = self.client.execute(
            "DELETE FROM public.codenexus_v2_code_drafts
             WHERE account_id = $1 AND scope_key = $2 AND problem_id = $3 AND language = $4",
            &[
                &actor.id(),
                &scope_key.trim(),
                &problem_id.trim(),
                &language,
            ],
        )?;
        Ok(deleted > 0)
    }

    // ── B4: Custom Code Templates ───────────────────────────────────────────

    pub fn list_code_templates(
        &mut self,
        actor: &Principal,
        language: Option<&str>,
    ) -> Result<Vec<CodeTemplate>> {
        if let Some(lang) = language {
            if !valid_language(lang) {
                return Err(PracticeExperienceError::InvalidInput("invalid_language").into());
            }
        }
        let rows = self.client.query(
            "SELECT id, language, name, source, is_default, created_at, updated_at
             FROM public.codenexus_v2_code_templates
             WHERE account_id = $1 AND ($2::text IS NULL OR language = $2)
             ORDER BY language ASC, is_default DESC, updated_at DESC, id DESC",
            &[&actor.id(), &language],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let bytes: Vec<u8> = r.get(3);
                CodeTemplate {
                    id: r.get(0),
                    language: r.get(1),
                    name: r.get(2),
                    source: String::from_utf8_lossy(&bytes).into_owned(),
                    is_default: r.get(4),
                    created_at: r.get(5),
                    updated_at: r.get(6),
                }
            })
            .collect())
    }

    pub fn create_code_template(
        &mut self,
        actor: &Principal,
        language: &str,
        name: &str,
        source: &str,
        is_default: bool,
    ) -> Result<CodeTemplate> {
        let trimmed_name = name.trim();
        if !valid_language(language)
            || trimmed_name.is_empty()
            || trimmed_name.chars().count() > MAX_TEMPLATE_NAME_CHARS
            || trimmed_name.contains('\0')
            || !valid_source(source, MAX_TEMPLATE_BYTES, false)
        {
            return Err(PracticeExperienceError::InvalidInput("invalid_code_template").into());
        }
        let mut tx = self.client.transaction()?;
        super::lock_account_writes(&mut tx, actor.id())?;
        let count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_code_templates WHERE account_id = $1",
                &[&actor.id()],
            )?
            .get(0);
        if count >= MAX_TEMPLATES_PER_ACCOUNT {
            return Err(PracticeExperienceError::LimitExceeded("template_limit_exceeded").into());
        }
        if is_default {
            tx.execute(
                "UPDATE public.codenexus_v2_code_templates
                 SET is_default = false
                 WHERE account_id = $1 AND language = $2 AND is_default",
                &[&actor.id(), &language],
            )?;
        }
        let bytes = source.as_bytes();
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_code_templates
                 (account_id, language, name, source, is_default)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id, created_at, updated_at",
            &[&actor.id(), &language, &trimmed_name, &bytes, &is_default],
        )?;
        tx.commit()?;
        Ok(CodeTemplate {
            id: row.get(0),
            language: language.to_owned(),
            name: trimmed_name.to_owned(),
            source: source.to_owned(),
            is_default,
            created_at: row.get(1),
            updated_at: row.get(2),
        })
    }

    pub fn update_code_template(
        &mut self,
        actor: &Principal,
        template_id: i64,
        name: &str,
        source: &str,
        is_default: bool,
    ) -> Result<CodeTemplate> {
        let trimmed_name = name.trim();
        if template_id <= 0
            || trimmed_name.is_empty()
            || trimmed_name.chars().count() > MAX_TEMPLATE_NAME_CHARS
            || trimmed_name.contains('\0')
            || !valid_source(source, MAX_TEMPLATE_BYTES, false)
        {
            return Err(PracticeExperienceError::InvalidInput("invalid_code_template").into());
        }
        let mut tx = self.client.transaction()?;
        super::lock_account_writes(&mut tx, actor.id())?;
        let existing = tx.query_opt(
            "SELECT language FROM public.codenexus_v2_code_templates
             WHERE id = $1 AND account_id = $2 FOR UPDATE",
            &[&template_id, &actor.id()],
        )?;
        let Some(existing_row) = existing else {
            return Err(PracticeExperienceError::NotFound.into());
        };
        let language: String = existing_row.get(0);
        if is_default {
            tx.execute(
                "UPDATE public.codenexus_v2_code_templates
                 SET is_default = false
                 WHERE account_id = $1 AND language = $2 AND id <> $3 AND is_default",
                &[&actor.id(), &language, &template_id],
            )?;
        }
        let bytes = source.as_bytes();
        let row = tx.query_one(
            "UPDATE public.codenexus_v2_code_templates
             SET name = $3,
                 source = $4,
                 is_default = $5,
                 updated_at = floor(extract(epoch FROM statement_timestamp()))::bigint
             WHERE id = $1 AND account_id = $2
             RETURNING created_at, updated_at",
            &[
                &template_id,
                &actor.id(),
                &trimmed_name,
                &bytes,
                &is_default,
            ],
        )?;
        tx.commit()?;
        Ok(CodeTemplate {
            id: template_id,
            language,
            name: trimmed_name.to_owned(),
            source: source.to_owned(),
            is_default,
            created_at: row.get(0),
            updated_at: row.get(1),
        })
    }

    pub fn delete_code_template(&mut self, actor: &Principal, template_id: i64) -> Result<bool> {
        if template_id <= 0 {
            return Err(PracticeExperienceError::InvalidInput("invalid_code_template").into());
        }
        let deleted = self.client.execute(
            "DELETE FROM public.codenexus_v2_code_templates WHERE id = $1 AND account_id = $2",
            &[&template_id, &actor.id()],
        )?;
        Ok(deleted > 0)
    }

    // ── B5: Knowledge Tag Mastery Graph ─────────────────────────────────────

    pub fn knowledge_mastery(&mut self, actor: &Principal) -> Result<MasteryReport> {
        self.knowledge_mastery_for_account(actor.id())
    }

    pub(super) fn knowledge_mastery_for_account(
        &mut self,
        account_id: &str,
    ) -> Result<MasteryReport> {
        let now: i64 = self
            .client
            .query_one(
                "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
                &[],
            )?
            .get(0);

        let rows = self.client.query(
            "WITH stats AS (
                 SELECT s.problem_id,
                        count(*)::bigint AS attempts,
                        count(*) FILTER (WHERE t.result = '\"accepted\"'::jsonb)::bigint AS accepted,
                        max(s.received_at)::bigint AS last_at
                 FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_learning_results t ON t.submission_id = s.id
                 WHERE s.learner_id = $1
                   AND s.class_id IS NULL
                   AND s.contest_id IS NULL
                   AND t.result IS NOT NULL
                   AND t.result <> '\"system_error\"'::jsonb
                 GROUP BY s.problem_id
             ),
             legacy AS (
                 SELECT DISTINCT problem_id
                 FROM public.codenexus_v2_legacy_receipts
                 WHERE owner = $1 AND confirmed_public_ac
             )
             SELECT c.problem_id, c.difficulty, c.tags,
                    COALESCE(st.attempts, 0),
                    COALESCE(st.accepted, 0),
                    (COALESCE(st.accepted, 0) > 0 OR lg.problem_id IS NOT NULL) AS solved,
                    st.last_at
             FROM public.codenexus_v2_visible_catalog c
             LEFT JOIN stats st ON st.problem_id = c.problem_id
             LEFT JOIN legacy lg ON lg.problem_id = c.problem_id",
            &[&account_id],
        )?;

        #[derive(Default)]
        struct TagAcc {
            catalog_count: usize,
            catalog_weight: f64,
            attempted_count: usize,
            attempted_weight: f64,
            solved_count: usize,
            solved_weight: f64,
            total_attempts: i64,
            total_accepted: i64,
            solved_problem_attempts: i64,
            last_activity_at: Option<i64>,
        }

        let mut solved_problems = 0usize;
        let mut by_tag: BTreeMap<String, TagAcc> = BTreeMap::new();

        for row in rows {
            let difficulty: String = row.get(1);
            let tags: Vec<String> = row.get(2);
            let attempts: i64 = row.get(3);
            let accepted: i64 = row.get(4);
            let solved: bool = row.get(5);
            let last_at: Option<i64> = row.get(6);
            if solved {
                solved_problems += 1;
            }
            let weight = difficulty_mastery_weight(&difficulty);
            let attempted = attempts > 0 || solved;
            let eff_attempts = if attempts > 0 {
                attempts
            } else if solved {
                1
            } else {
                0
            };
            let eff_accepted = if accepted > 0 {
                accepted
            } else if solved {
                1
            } else {
                0
            };

            for raw_tag in tags {
                let tag = raw_tag.trim();
                if tag.is_empty() {
                    continue;
                }
                let acc = by_tag.entry(tag.to_owned()).or_default();
                acc.catalog_count += 1;
                acc.catalog_weight += weight;
                if attempted {
                    acc.attempted_count += 1;
                    acc.attempted_weight += weight;
                    acc.total_attempts += eff_attempts;
                    acc.total_accepted += eff_accepted;
                    if let Some(ts) = last_at {
                        acc.last_activity_at = Some(acc.last_activity_at.map_or(ts, |p| p.max(ts)));
                    }
                }
                if solved {
                    acc.solved_count += 1;
                    acc.solved_weight += weight;
                    acc.solved_problem_attempts += eff_attempts;
                }
            }
        }

        let mut items = Vec::with_capacity(by_tag.len());
        let mut attempted_tags = 0usize;
        let mut mastered_tags = 0usize;
        let mut score_sum = 0u64;

        for (tag, acc) in by_tag {
            let pass_rate_bp: u16 = if acc.total_attempts > 0 {
                let bp = (acc.total_accepted * 10_000) / acc.total_attempts;
                u16::try_from(bp.clamp(0, 10_000)).unwrap_or(0)
            } else {
                0
            };
            let days_since = acc.last_activity_at.map(|ts| (now - ts).max(0) / 86_400);
            let (score, level) = compute_tag_mastery_score(
                acc.solved_weight,
                acc.attempted_weight,
                acc.catalog_weight,
                acc.solved_count,
                acc.attempted_count,
                pass_rate_bp,
                days_since,
            );
            let avg_attempts = if acc.solved_count > 0 {
                ((acc.solved_problem_attempts as f64 / acc.solved_count as f64) * 100.0).round()
                    / 100.0
            } else if acc.attempted_count > 0 {
                ((acc.total_attempts as f64 / acc.attempted_count as f64) * 100.0).round() / 100.0
            } else {
                0.0
            };
            if acc.attempted_count > 0 {
                attempted_tags += 1;
                score_sum += u64::from(score);
            }
            if level == "mastered" {
                mastered_tags += 1;
            }
            items.push(TagMasteryItem {
                tag,
                score,
                level: level.to_owned(),
                solved_count: acc.solved_count,
                attempted_count: acc.attempted_count,
                catalog_count: acc.catalog_count,
                pass_rate_bp,
                avg_attempts,
                last_activity_at: acc.last_activity_at,
            });
        }

        items.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.attempted_count.cmp(&a.attempted_count))
                .then_with(|| b.catalog_count.cmp(&a.catalog_count))
                .then_with(|| a.tag.cmp(&b.tag))
        });

        let overall_score = if attempted_tags > 0 {
            u8::try_from((score_sum / attempted_tags as u64).min(100)).unwrap_or(0)
        } else {
            0
        };

        Ok(MasteryReport {
            overall_score,
            total_tags: items.len(),
            attempted_tags,
            mastered_tags,
            solved_problems,
            tags: items,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaced_repetition_advances_through_1_3_7_14_days_to_mastered() {
        let t0 = 1_700_000_000;
        let (s1, m1, d1) = advance_review_stage(0, t0);
        assert_eq!((s1, m1, d1), (1, None, Some(t0 + 86_400)));
        let (s2, m2, d2) = advance_review_stage(s1, t0);
        assert_eq!((s2, m2, d2), (2, None, Some(t0 + 259_200)));
        let (s3, m3, d3) = advance_review_stage(s2, t0);
        assert_eq!((s3, m3, d3), (3, None, Some(t0 + 604_800)));
        let (s4, m4, d4) = advance_review_stage(s3, t0);
        assert_eq!((s4, m4, d4), (4, None, Some(t0 + 1_209_600)));
        let (s5, m5, d5) = advance_review_stage(s4, t0);
        assert_eq!((s5, m5, d5), (4, Some(t0), None));
    }

    #[test]
    fn mastery_score_rewards_solved_depth_and_caps_unsolved_attempts() {
        assert_eq!(
            compute_tag_mastery_score(0.0, 0.0, 5.0, 0, 0, 0, None),
            (0, "weak")
        );
        let (unsolved_score, unsolved_level) =
            compute_tag_mastery_score(0.0, 4.0, 4.0, 0, 2, 0, Some(1));
        assert!(unsolved_score <= 20 && unsolved_level == "weak");

        let (mastered_score, mastered_level) =
            compute_tag_mastery_score(12.0, 12.0, 12.0, 4, 4, 10_000, Some(2));
        assert_eq!((mastered_score, mastered_level), (100, "mastered"));

        let (decayed_score, _) =
            compute_tag_mastery_score(12.0, 12.0, 12.0, 4, 4, 10_000, Some(200));
        assert_eq!(decayed_score, 85);
    }
}
