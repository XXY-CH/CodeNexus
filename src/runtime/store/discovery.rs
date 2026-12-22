use std::collections::BTreeMap;

use serde::Deserialize;

use super::{catalog::entry, CatalogPage, Principal, Result, StmtKey, Store};
use crate::progression::Difficulty;

const CATALOG_PAGE_SQL: &str = "SELECT problem_id,revision,title,difficulty,tags,
 (SELECT count(*) FROM public.codenexus_v2_submissions s WHERE s.problem_id=catalog.problem_id AND s.class_id IS NULL AND s.contest_id IS NULL) AS submission_count,
 (SELECT count(*) FROM public.codenexus_v2_submissions s JOIN public.codenexus_v2_all_tasks t ON t.submission_id=s.id WHERE s.problem_id=catalog.problem_id AND s.class_id IS NULL AND s.contest_id IS NULL AND t.result='\"accepted\"'::jsonb) AS accepted_count
 FROM public.codenexus_v2_visible_catalog catalog
 WHERE ($1::text IS NULL OR problem_id COLLATE \"C\">$1)
   AND ($2::text IS NULL OR tags @> ARRAY[$2::text])
   AND ($3::text IS NULL OR difficulty=$3)
   AND ($4::text IS NULL OR lower(problem_id)=lower($4))
   AND ($5::text IS NULL OR strpos(lower(title),lower($5))>0)
   AND ($10::text IS NULL OR strpos(lower(problem_id),lower($10))>0 OR strpos(lower(title),lower($10))>0)
   AND ($6::boolean IS NULL OR $6=EXISTS (
        SELECT 1 FROM public.codenexus_v2_practice_evidence e
        WHERE e.problem_id=catalog.problem_id AND e.owner=$8))
   AND ($7::boolean IS NULL OR $7=EXISTS (
        SELECT 1 FROM public.codenexus_v2_practice_evidence e
        WHERE e.problem_id=catalog.problem_id AND e.owner=$8 AND e.solved))
 ORDER BY problem_id COLLATE \"C\" LIMIT $9";

const PUBLIC_SOLVED_BY_DIFFICULTY_SQL: &str = "SELECT c.difficulty, count(*) FROM (
     SELECT DISTINCT e.problem_id FROM public.codenexus_v2_practice_evidence e
     WHERE e.owner=$1 AND e.solved
 ) solved JOIN public.codenexus_v2_visible_catalog c USING (problem_id)
 GROUP BY c.difficulty";

/// Escape SQL LIKE metacharacters (`\`, `%`, `_`) so untrusted search terms
/// match literally when used with `ESCAPE '\'`.
#[allow(dead_code)]
pub(crate) fn escape_like_literal(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PracticeProgress {
    Unattempted,
    Attempted,
    Solved,
}

#[derive(Default)]
pub struct CatalogFilter {
    pub after: Option<String>,
    pub solved: Option<bool>,
    pub tag: Option<String>,
    pub difficulty: Option<Difficulty>,
    pub problem_id: Option<String>,
    pub title: Option<String>,
    pub query: Option<String>,
    pub progress: Option<PracticeProgress>,
}

impl CatalogFilter {
    pub fn personal(&self) -> bool {
        self.solved.is_some() || self.progress.is_some()
    }
}

impl Store {
    pub fn public_catalog(
        &mut self,
        viewer: &Principal,
        filter: &CatalogFilter,
        limit: u16,
    ) -> Result<CatalogPage> {
        self.catalog_page(Some(viewer.id()), filter, limit)
    }

    pub fn guest_catalog(&mut self, filter: &CatalogFilter, limit: u16) -> Result<CatalogPage> {
        if filter.personal() {
            return Err("practice progress requires a signed-in viewer".into());
        }
        self.catalog_page(None, filter, limit)
    }

    fn catalog_page(
        &mut self,
        owner: Option<&str>,
        filter: &CatalogFilter,
        limit: u16,
    ) -> Result<CatalogPage> {
        if !(1..=100).contains(&limit) {
            return Err("catalog limit must be 1..100".into());
        }
        let (attempted, solved) = match (filter.progress, filter.solved) {
            (None, solved) => (None, solved),
            (Some(PracticeProgress::Unattempted), None) => (Some(false), None),
            (Some(PracticeProgress::Attempted), None) => (Some(true), Some(false)),
            (Some(PracticeProgress::Solved), None) => (None, Some(true)),
            (Some(_), Some(_)) => return Err("choose either progress or solved".into()),
        };
        if filter.after.as_deref().is_some_and(|v| v.contains('\0')) {
            return Err("invalid catalog cursor".into());
        }
        if [
            filter.tag.as_deref(),
            filter.problem_id.as_deref(),
            filter.title.as_deref(),
            filter.query.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|v| v.contains('\0') || v.len() > 1024)
        {
            return Ok(CatalogPage {
                problems: Vec::new(),
                next: None,
            });
        }
        let difficulty = serde_json::to_value(filter.difficulty)?;
        let stmt = self.prepare_cached(StmtKey::CatalogPage, CATALOG_PAGE_SQL)?;
        let rows = self.client.query(
            &stmt,
            &[
                &filter.after,
                &filter.tag,
                &difficulty.as_str(),
                &filter.problem_id,
                &filter.title,
                &attempted,
                &solved,
                &owner,
                &(i64::from(limit) + 1),
                &filter.query,
            ],
        )?;
        catalog_page_from_rows(&rows, limit)
    }

    /// Count distinct public-practice solves using each problem's current public
    /// difficulty. Only currently visible catalog entries contribute.
    pub fn public_solved_by_difficulty(
        &mut self,
        viewer: &Principal,
    ) -> Result<BTreeMap<String, i64>> {
        let stmt = self.prepare_cached(
            StmtKey::PublicSolvedByDifficulty,
            PUBLIC_SOLVED_BY_DIFFICULTY_SQL,
        )?;
        let rows = self.client.query(&stmt, &[&viewer.id()])?;
        Ok(rows
            .into_iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect())
    }
}

pub(super) fn catalog_page_from_rows(rows: &[postgres::Row], limit: u16) -> Result<CatalogPage> {
    let more = rows.len() > usize::from(limit);
    let problems = rows
        .iter()
        .take(usize::from(limit))
        .map(entry)
        .collect::<Result<Vec<_>>>()?;
    let next = problems
        .last()
        .filter(|_| more)
        .map(|p| p.problem_id.clone());
    Ok(CatalogPage { problems, next })
}
