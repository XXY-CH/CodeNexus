use serde::Serialize;

use codenexus_core::{
    identity::{Principal, Role},
    runtime::Result,
};

use super::CommunityStore;

const MAX_TITLE_BYTES: usize = 200;
const MAX_BODY_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct DiscussionPost {
    pub id: i64,
    pub problem_id: String,
    pub author_id: String,
    pub author_name: String,
    pub author_role: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommunityError {
    NotFound,
    Forbidden,
    InvalidInput,
    SolveRequiredForEditorial,
}

impl std::fmt::Display for CommunityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for CommunityError {}

impl CommunityStore {
    pub fn list_discussions(
        &mut self,
        problem_id: &str,
        limit: i64,
    ) -> Result<Vec<DiscussionPost>> {
        let clamped = limit.clamp(1, 100);
        if problem_id.is_empty() || problem_id.contains('\0') {
            return Err(CommunityError::NotFound.into());
        }
        let canonical: Option<String> = self
            .client
            .query_opt(
                "SELECT problem_id FROM public.codenexus_v2_visible_catalog
                 WHERE problem_id = $1 OR lower(problem_id) = lower($1)
                 ORDER BY (problem_id = $1) DESC LIMIT 1",
                &[&problem_id],
            )?
            .map(|r| r.get(0));
        let Some(canonical) = canonical else {
            return Err(CommunityError::NotFound.into());
        };
        let rows = self.client.query(
            "SELECT d.id, d.problem_id, d.author_id,
                    COALESCE(NULLIF(rn.display_name, ''), d.author_id) AS author_name,
                    d.author_role, d.kind, d.title, d.body, d.created_at
             FROM public.codenexus_v2_problem_discussions d
             LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = d.author_id
             WHERE d.problem_id = $1 AND d.hidden_at IS NULL
             ORDER BY (d.kind = 'editorial') DESC, d.id DESC
             LIMIT $2",
            &[&canonical, &clamped],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| DiscussionPost {
                id: r.get(0),
                problem_id: r.get(1),
                author_id: r.get(2),
                author_name: r.get(3),
                author_role: r.get(4),
                kind: r.get(5),
                title: r.get(6),
                body: r.get(7),
                created_at: r.get(8),
            })
            .collect())
    }

    pub fn create_discussion(
        &mut self,
        principal: &Principal,
        problem_id: &str,
        kind: &str,
        title: &str,
        body: &str,
    ) -> Result<DiscussionPost> {
        let title = title.trim();
        let body = body.trim();
        if !matches!(kind, "discussion" | "editorial")
            || problem_id.is_empty()
            || problem_id.contains('\0')
            || title.is_empty()
            || title.len() > MAX_TITLE_BYTES
            || title.contains('\0')
            || body.is_empty()
            || body.len() > MAX_BODY_BYTES
            || body.contains('\0')
        {
            return Err(CommunityError::InvalidInput.into());
        }
        let canonical: Option<String> = self
            .client
            .query_opt(
                "SELECT problem_id FROM public.codenexus_v2_visible_catalog
                 WHERE problem_id = $1 OR lower(problem_id) = lower($1)
                 ORDER BY (problem_id = $1) DESC LIMIT 1",
                &[&problem_id],
            )?
            .map(|r| r.get(0));
        let Some(canonical) = canonical else {
            return Err(CommunityError::NotFound.into());
        };
        if kind == "editorial" && principal.role() != Role::Teacher {
            let solved: bool = self
                .client
                .query_one(
                    "SELECT EXISTS (
                         SELECT 1 FROM public.codenexus_v2_submissions s
                         JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                         WHERE s.learner_id = $1 AND s.problem_id = $2
                           AND s.contest_id IS NULL AND s.class_id IS NULL
                           AND t.result = '\"accepted\"'::jsonb
                     )",
                    &[&principal.id(), &canonical],
                )?
                .get(0);
            if !solved {
                return Err(CommunityError::SolveRequiredForEditorial.into());
            }
        }
        let author_role = match principal.role() {
            Role::Teacher => "teacher",
            Role::Student => "student",
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let row = self.client.query_one(
            "INSERT INTO public.codenexus_v2_problem_discussions
                 (problem_id, author_id, author_role, kind, title, body, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             RETURNING id, problem_id, author_id, author_role, kind, title, body, created_at",
            &[
                &canonical,
                &principal.id(),
                &author_role,
                &kind,
                &title,
                &body,
                &now,
            ],
        )?;
        let author_name: String = self
            .client
            .query_opt(
                "SELECT NULLIF(display_name, '') FROM public.codenexus_v2_practice_ranking_names WHERE account_id = $1",
                &[&principal.id()],
            )?
            .and_then(|r| r.get::<_, Option<String>>(0))
            .unwrap_or_else(|| principal.id().to_owned());
        Ok(DiscussionPost {
            id: row.get(0),
            problem_id: row.get(1),
            author_id: row.get(2),
            author_name,
            author_role: row.get(3),
            kind: row.get(4),
            title: row.get(5),
            body: row.get(6),
            created_at: row.get(7),
        })
    }

    pub fn delete_discussion(
        &mut self,
        principal: &Principal,
        problem_id: &str,
        post_id: i64,
    ) -> Result<()> {
        if problem_id.is_empty() || problem_id.contains('\0') {
            return Err(CommunityError::NotFound.into());
        }
        let existing = self.client.query_opt(
            "SELECT author_id FROM public.codenexus_v2_problem_discussions
             WHERE id = $1 AND lower(problem_id) = lower($2)",
            &[&post_id, &problem_id],
        )?;
        let Some(existing) = existing else {
            return Err(CommunityError::NotFound.into());
        };
        let author_id: String = existing.get(0);
        if author_id != principal.id() && principal.role() != Role::Teacher {
            return Err(CommunityError::Forbidden.into());
        }
        self.client.execute(
            "DELETE FROM public.codenexus_v2_problem_discussions WHERE id = $1",
            &[&post_id],
        )?;
        Ok(())
    }
}
