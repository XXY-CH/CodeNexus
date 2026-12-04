use serde::Serialize;

use super::{Principal, Result, Store};
use crate::{ide::PublicSample, progression::Difficulty};

pub struct PublicProblem<'a> {
    pub problem_id: &'a str,
    pub revision: &'a str,
    pub title: &'a str,
    pub statement: &'a str,
    pub difficulty: Difficulty,
    pub tags: &'a [&'a str],
    pub samples: &'a [PublicSample],
}

#[derive(Default)]
pub struct CatalogFilter {
    pub after: Option<String>,
    pub solved: Option<bool>,
    pub tag: Option<String>,
    pub difficulty: Option<Difficulty>,
    pub problem_id: Option<String>,
}

#[derive(Serialize)]
pub struct CatalogEntry {
    pub problem_id: String,
    pub revision: String,
    pub title: String,
    pub difficulty: Difficulty,
    pub color: crate::progression::Color,
    pub tags: Vec<String>,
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
}

fn entry(row: &postgres::Row) -> Result<CatalogEntry> {
    let difficulty: Difficulty = serde_json::from_value(serde_json::Value::String(row.get(3)))?;
    Ok(CatalogEntry {
        problem_id: row.get(0),
        revision: row.get(1),
        title: row.get(2),
        difficulty,
        color: difficulty.label().1,
        tags: row.get(4),
    })
}

impl Store {
    /// A trusted publisher explicitly selects the visible revision and its public samples.
    /// Test cases and submissions never populate the catalog implicitly.
    pub fn publish_public_problem(&mut self, problem: PublicProblem<'_>) -> Result<()> {
        if [problem.problem_id, problem.revision, problem.title]
            .iter()
            .any(|v| v.trim().is_empty() || v.len() > 256)
            || problem.statement.trim().is_empty()
            || problem.statement.len() > 256 * 1024
            || problem.tags.len() > 32
            || problem
                .tags
                .iter()
                .any(|v| v.trim().is_empty() || v.len() > 128)
            || problem.samples.len() > 16
        {
            return Err("invalid public problem metadata".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        if problem
            .samples
            .iter()
            .any(|s| s.id().len() > 256 || !ids.insert(s.id()))
        {
            return Err("invalid public sample IDs".into());
        }
        let samples = serde_json::to_value(problem.samples)?;
        let difficulty = serde_json::to_value(problem.difficulty)?;
        self.client.execute("INSERT INTO public.codenexus_v2_public_catalog
            (problem_id,revision,title,statement,difficulty,tags,samples) VALUES($1,$2,$3,$4,$5,$6,$7)
            ON CONFLICT(problem_id) DO UPDATE SET revision=excluded.revision,title=excluded.title,
            statement=excluded.statement,difficulty=excluded.difficulty,tags=excluded.tags,samples=excluded.samples",
            &[&problem.problem_id,&problem.revision,&problem.title,&problem.statement,&difficulty.as_str(),&problem.tags,&samples])?;
        Ok(())
    }

    pub fn public_catalog(
        &mut self,
        viewer: &Principal,
        filter: &CatalogFilter,
        limit: u16,
    ) -> Result<CatalogPage> {
        if !(1..=100).contains(&limit) {
            return Err("catalog limit must be 1..100".into());
        }
        let difficulty = serde_json::to_value(filter.difficulty)?;
        let rows = self.client.query("SELECT problem_id,revision,title,difficulty,tags FROM public.codenexus_v2_public_catalog catalog
            WHERE ($1::text IS NULL OR problem_id COLLATE \"C\">$1) AND ($2::text IS NULL OR $2=ANY(tags))
            AND ($3::text IS NULL OR difficulty=$3) AND ($4::text IS NULL OR problem_id=$4)
            AND ($6::boolean IS NULL OR $6=EXISTS (
                SELECT 1 FROM public.codenexus_v2_submissions s
                JOIN public.codenexus_v2_all_tasks t ON t.submission_id=s.id
                WHERE s.problem_id=catalog.problem_id AND s.learner_id=$7
                AND s.class_id IS NULL AND s.contest_id IS NULL AND t.result=to_jsonb('accepted'::text)))
            ORDER BY problem_id COLLATE \"C\" LIMIT $5", &[&filter.after,&filter.tag,&difficulty.as_str(),&filter.problem_id,&(i64::from(limit)+1),&filter.solved,&viewer.id()])?;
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

    pub fn public_problem(&mut self, id: &str) -> Result<Option<ProblemDetail>> {
        self.client.query_opt("SELECT problem_id,revision,title,difficulty,tags,statement,samples FROM public.codenexus_v2_public_catalog WHERE problem_id=$1", &[&id])?
            .as_ref().map(|row| Ok(ProblemDetail { entry: entry(row)?, statement: row.get(5), samples: row.get(6) })).transpose()
    }
}
