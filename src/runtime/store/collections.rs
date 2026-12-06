use serde::Serialize;

use super::{discovery::catalog_page_from_rows, CatalogPage, Principal, Result, StmtKey, Store};

const MY_PROBLEM_LISTS_SQL: &str = "SELECT list_key,title FROM public.codenexus_v2_personal_lists
 WHERE owner=$1 AND list_key<>'' AND ($2::text IS NULL OR list_key COLLATE \"C\">$2)
 ORDER BY list_key COLLATE \"C\" LIMIT $3";

const SAVED_PROBLEMS_SQL: &str = "SELECT p.problem_id,p.revision,p.title,p.difficulty,p.tags
 FROM public.codenexus_v2_saved_problems i JOIN public.codenexus_v2_visible_catalog p USING (problem_id)
 WHERE i.owner=$1 AND i.list_key=$2 AND ($3::text IS NULL OR i.problem_id COLLATE \"C\">$3)
 ORDER BY i.problem_id COLLATE \"C\" LIMIT $4";

#[derive(Clone, Copy)]
pub enum ProblemShelf<'a> {
    Favorites,
    List(&'a str),
}

impl<'a> ProblemShelf<'a> {
    fn key(self) -> Result<&'a str> {
        match self {
            Self::Favorites => Ok(""),
            Self::List(key) => checked_text(key),
        }
    }
}

fn checked_text(value: &str) -> Result<&str> {
    if value.trim().is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
        return Err("invalid list name or ID".into());
    }
    Ok(value)
}

fn page_limit(limit: u16) -> Result<i64> {
    (1..=100)
        .contains(&limit)
        .then_some(i64::from(limit) + 1)
        .ok_or_else(|| "list limit must be 1..100".into())
}

#[derive(Serialize)]
pub struct PersonalList {
    pub key: String,
    pub title: String,
}

#[derive(Serialize)]
pub struct PersonalListsPage {
    pub lists: Vec<PersonalList>,
    pub next: Option<String>,
}

impl Store {
    /// A caller chooses a stable list key within their account. False means it already exists.
    pub fn create_problem_list(
        &mut self,
        viewer: &Principal,
        key: &str,
        title: &str,
    ) -> Result<bool> {
        Ok(self.client.execute("INSERT INTO public.codenexus_v2_personal_lists(owner,list_key,title) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING", &[&viewer.id(), &checked_text(key)?, &checked_text(title)?])? == 1)
    }

    pub fn rename_problem_list(
        &mut self,
        viewer: &Principal,
        key: &str,
        title: &str,
    ) -> Result<bool> {
        Ok(self.client.execute(
            "UPDATE public.codenexus_v2_personal_lists SET title=$3 WHERE owner=$1 AND list_key=$2",
            &[&viewer.id(), &checked_text(key)?, &checked_text(title)?],
        )? == 1)
    }

    pub fn delete_problem_list(&mut self, viewer: &Principal, key: &str) -> Result<bool> {
        Ok(self.client.execute(
            "DELETE FROM public.codenexus_v2_personal_lists WHERE owner=$1 AND list_key=$2",
            &[&viewer.id(), &checked_text(key)?],
        )? == 1)
    }

    pub fn my_problem_lists(
        &mut self,
        viewer: &Principal,
        after: Option<&str>,
        limit: u16,
    ) -> Result<PersonalListsPage> {
        if after.is_some_and(|v| v.contains('\0')) {
            return Err("invalid list cursor".into());
        }
        let page = page_limit(limit)?;
        let stmt = self.prepare_cached(StmtKey::MyProblemLists, MY_PROBLEM_LISTS_SQL)?;
        let rows = self.client.query(&stmt, &[&viewer.id(), &after, &page])?;
        let more = rows.len() > usize::from(limit);
        let lists: Vec<_> = rows
            .into_iter()
            .take(usize::from(limit))
            .map(|r| PersonalList {
                key: r.get(0),
                title: r.get(1),
            })
            .collect();
        let next = lists.last().filter(|_| more).map(|r| r.key.clone());
        Ok(PersonalListsPage { lists, next })
    }

    /// Returns true for both a new save and a retry. A missing list or invisible problem returns false.
    pub fn save_problem(
        &mut self,
        viewer: &Principal,
        shelf: ProblemShelf<'_>,
        problem_id: &str,
    ) -> Result<bool> {
        let key = shelf.key()?;
        if problem_id.is_empty() || problem_id.contains('\0') {
            return Ok(false);
        }
        let mut tx = self.client.transaction()?;
        if matches!(shelf, ProblemShelf::Favorites) {
            tx.execute(
                "INSERT INTO public.codenexus_v2_personal_lists(owner,list_key,title)
                VALUES ($1,'','') ON CONFLICT DO NOTHING",
                &[&viewer.id()],
            )?;
        }
        let row = tx.query_one(
            "WITH eligible AS (
                SELECT l.owner,l.list_key,p.problem_id FROM public.codenexus_v2_personal_lists l
                JOIN public.codenexus_v2_visible_catalog p ON p.problem_id=$3
                WHERE l.owner=$1 AND l.list_key=$2 FOR KEY SHARE OF l
            ), saved AS (
                INSERT INTO public.codenexus_v2_saved_problems(owner,list_key,problem_id)
                SELECT owner,list_key,problem_id FROM eligible ON CONFLICT DO NOTHING
            ) SELECT EXISTS (SELECT FROM eligible)",
            &[&viewer.id(), &key, &problem_id],
        )?;
        tx.commit()?;
        Ok(row.get(0))
    }

    /// An idempotent removal reveals no information about unpublished material.
    pub fn remove_saved_problem(
        &mut self,
        viewer: &Principal,
        shelf: ProblemShelf<'_>,
        problem_id: &str,
    ) -> Result<()> {
        let key = shelf.key()?;
        if problem_id.contains('\0') {
            return Ok(());
        }
        self.client.execute("DELETE FROM public.codenexus_v2_saved_problems WHERE owner=$1 AND list_key=$2 AND problem_id=$3", &[&viewer.id(), &key, &problem_id])?;
        Ok(())
    }

    /// The cursor and page contain only current public entries, including their latest visible revision.
    pub fn saved_problems(
        &mut self,
        viewer: &Principal,
        shelf: ProblemShelf<'_>,
        after: Option<&str>,
        limit: u16,
    ) -> Result<CatalogPage> {
        let key = shelf.key()?;
        if after.is_some_and(|v| v.contains('\0')) {
            return Err("invalid list cursor".into());
        }
        let page = page_limit(limit)?;
        let stmt = self.prepare_cached(StmtKey::SavedProblems, SAVED_PROBLEMS_SQL)?;
        let rows = self
            .client
            .query(&stmt, &[&viewer.id(), &key, &after, &page])?;
        catalog_page_from_rows(&rows, limit)
    }
}
