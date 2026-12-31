use serde::Serialize;

use super::{Result, StmtKey, Store};
use crate::runtime::runner::ExecutionLimits;
use crate::{ide::PublicSample, progression::Difficulty};

pub use authoring::{
    authorize_problem_binding, authorize_problem_bindings, problem_similarity,
    ProblemBindingUnavailable,
};

pub struct PublicProblem<'a> {
    pub problem_id: &'a str,
    pub revision: &'a str,
    pub title: &'a str,
    pub statement: &'a str,
    pub difficulty: Difficulty,
    pub tags: &'a [&'a str],
    pub samples: &'a [PublicSample],
}

#[derive(Serialize)]
pub struct CatalogEntry {
    pub problem_id: String,
    pub revision: String,
    pub title: String,
    pub difficulty: Difficulty,
    pub color: crate::progression::Color,
    pub tags: Vec<String>,
    pub submission_count: i64,
    pub accepted_count: i64,
}

#[derive(Serialize)]
pub struct CatalogPage {
    pub problems: Vec<CatalogEntry>,
    pub next: Option<String>,
}

#[derive(Serialize)]
pub struct ProblemDetail {
    #[serde(flatten)]
    pub entry: CatalogEntry,
    pub statement: String,
    pub samples: serde_json::Value,
    pub limits: ExecutionLimits,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language_time_ms: Option<std::collections::BTreeMap<&'static str, u32>>,
    pub io_mode: crate::runtime::IoMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub io_filename: Option<String>,
    pub answer_only: bool,
}

pub(super) fn entry(row: &postgres::Row) -> Result<CatalogEntry> {
    let difficulty: Difficulty = serde_json::from_value(serde_json::Value::String(row.get(3)))?;
    let submission_count = row.try_get::<_, i64>("submission_count").unwrap_or(0);
    let accepted_count = row.try_get::<_, i64>("accepted_count").unwrap_or(0);
    Ok(CatalogEntry {
        problem_id: row.get(0),
        revision: row.get(1),
        title: row.get(2),
        difficulty,
        color: difficulty.label().1,
        tags: row.get(4),
        submission_count,
        accepted_count,
    })
}

mod authoring;
use authoring::lock_problem;
pub use authoring::{AuthoringError, DraftDetail, ProblemPublication, TeacherRevision};

fn detail(row: &postgres::Row) -> Result<ProblemDetail> {
    let io_mode = row
        .try_get::<_, &str>("io_mode")
        .map(crate::runtime::IoMode::from_db)
        .unwrap_or_default();
    let io_filename = row
        .try_get::<_, Option<String>>("io_filename")
        .ok()
        .flatten();
    let answer_only = row.try_get::<_, bool>("answer_only").unwrap_or(false);
    let limits = super::limits_from_row(row)?;
    Ok(ProblemDetail {
        entry: entry(row)?,
        statement: row.get(5),
        samples: row.get(6),
        limits,
        language_time_ms: limits.language_times(),
        io_mode,
        io_filename,
        answer_only,
    })
}

fn validate_metadata(problem: &PublicProblem<'_>, draft: bool) -> Result<()> {
    if [problem.problem_id, problem.revision, problem.title]
        .iter()
        .any(|v| v.trim().is_empty() || v.len() > 256 || v.contains('\0'))
        || (!draft && problem.statement.trim().is_empty())
        || problem.statement.len() > 256 * 1024
        || problem.statement.contains('\0')
        || problem.tags.len() > 32
        || problem
            .tags
            .iter()
            .any(|v| v.trim().is_empty() || v.len() > 128 || v.contains('\0'))
        || problem.samples.len() > 16
    {
        return Err("invalid public problem metadata".into());
    }
    let mut ids = std::collections::BTreeSet::new();
    if problem.samples.iter().any(|s| {
        s.id().len() > 256
            || s.id().contains('\0')
            || s.input().contains('\0')
            || s.expected().contains('\0')
            || !ids.insert(s.id())
    }) {
        return Err("invalid public sample IDs".into());
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn validate_metadata_for_test(problem: &PublicProblem<'_>, draft: bool) -> Result<()> {
    validate_metadata(problem, draft)
}

const PUBLIC_PROBLEM_SQL: &str = "SELECT c.problem_id,c.revision,c.title,c.difficulty,c.tags,
 c.statement,c.samples,v.time_limit_ms,v.memory_limit_mib,
 v.io_mode,v.io_filename,v.answer_only,v.time_policy,
 (SELECT count(*) FROM public.codenexus_v2_submissions s WHERE s.problem_id=c.problem_id AND s.class_id IS NULL AND s.contest_id IS NULL) AS submission_count,
 (SELECT count(*) FROM public.codenexus_v2_submissions s JOIN public.codenexus_v2_all_tasks t ON t.submission_id=s.id WHERE s.problem_id=c.problem_id AND s.class_id IS NULL AND s.contest_id IS NULL AND t.result='\"accepted\"'::jsonb) AS accepted_count
 FROM public.codenexus_v2_visible_catalog c
 JOIN public.codenexus_v2_problem_versions v USING(problem_id,revision)
 WHERE c.problem_id=$1 OR lower(c.problem_id)=lower($1)
 ORDER BY (c.problem_id=$1) DESC LIMIT 1";

impl Store {
    /// A trusted publisher explicitly selects the visible revision and its public samples.
    /// Test cases and submissions never populate the catalog implicitly.
    pub fn publish_public_problem(&mut self, problem: PublicProblem<'_>) -> Result<()> {
        validate_metadata(&problem, false)?;
        let mut tx = self.client.transaction()?;
        lock_problem(&mut tx, problem.problem_id)?;
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_problem_authors WHERE problem_id=$1",
                &[&problem.problem_id],
            )?
            .is_some()
        {
            return Err("teacher-owned problems require the author publication API".into());
        }
        let samples = serde_json::to_value(problem.samples)?;
        let difficulty = serde_json::to_value(problem.difficulty)?;
        tx.execute("INSERT INTO public.codenexus_v2_public_catalog
            (problem_id,revision,title,statement,difficulty,tags,samples) VALUES($1,$2,$3,$4,$5,$6,$7)
            ON CONFLICT(problem_id) DO UPDATE SET revision=excluded.revision,title=excluded.title,
            statement=excluded.statement,difficulty=excluded.difficulty,tags=excluded.tags,samples=excluded.samples",
            &[&problem.problem_id,&problem.revision,&problem.title,&problem.statement,&difficulty.as_str(),&problem.tags,&samples])?;
        // Preserve the exact statement when a trusted publisher later advances the catalog.
        let stored = tx.execute("INSERT INTO public.codenexus_v2_problem_statements AS s
            (problem_id,revision,title,statement,difficulty,tags,samples)
            VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(problem_id,revision) DO UPDATE
            SET title=s.title WHERE (s.title,s.statement,s.difficulty,s.tags,s.samples) =
              (excluded.title,excluded.statement,excluded.difficulty,excluded.tags,excluded.samples)",
            &[&problem.problem_id,&problem.revision,&problem.title,&problem.statement,&difficulty.as_str(),&problem.tags,&samples])?;
        if stored != 1 {
            return Err("published problem revision is immutable".into());
        }
        tx.commit()?;
        Ok(())
    }

    pub fn public_problem(&mut self, id: &str) -> Result<Option<ProblemDetail>> {
        if id.is_empty() || id.contains('\0') {
            return Ok(None);
        }
        let stmt = self.prepare_cached(StmtKey::PublicProblem, PUBLIC_PROBLEM_SQL)?;
        self.client
            .query_opt(&stmt, &[&id])?
            .as_ref()
            .map(detail)
            .transpose()
    }
}
