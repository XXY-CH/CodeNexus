use serde::Serialize;

use super::{Principal, Result, Store};
use crate::identity::Role;

const MAX_TEXT_BYTES: usize = 4096;

#[derive(Debug, Clone, Serialize)]
pub struct ContestClarification {
    pub id: i64,
    pub contest_id: String,
    pub author_id: String,
    pub problem_id: Option<String>,
    pub is_announcement: bool,
    pub question: String,
    pub answer: Option<String>,
    pub answered_by: Option<String>,
    pub answered_at: Option<i64>,
    pub is_public: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClarificationError {
    NotFound,
    Forbidden,
    InvalidInput,
}

impl std::fmt::Display for ClarificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ClarificationError {}

impl Store {
    pub fn list_contest_clarifications(
        &mut self,
        principal: &Principal,
        contest_id: &str,
    ) -> Result<Vec<ContestClarification>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ClarificationError::NotFound.into());
        }
        let is_teacher = principal.role() == Role::Teacher;
        let access = self.client.query_opt(
            "SELECT ($2 AND organizer_id = $3) AS is_organizer,
                    spectator_scoreboard,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations r
                        WHERE r.contest_id = c.contest_id AND r.learner_id = $3
                    ) AS registered
             FROM public.codenexus_v2_contests c
             WHERE c.contest_id = $1",
            &[&contest_id, &is_teacher, &principal.id()],
        )?;
        let Some(access) = access else {
            return Err(ClarificationError::NotFound.into());
        };
        let is_organizer: bool = access.get(0);
        let spectator: bool = access.get(1);
        let registered: bool = access.get(2);
        if !is_organizer && !registered && !spectator {
            return Err(ClarificationError::Forbidden.into());
        }
        let rows = self.client.query(
            "SELECT id, contest_id, author_id, problem_id, is_announcement, question,
                    answer, answered_by, answered_at, is_public, created_at
             FROM public.codenexus_v2_contest_clarifications
             WHERE contest_id = $1
               AND ($2 OR is_announcement OR is_public OR author_id = $3)
             ORDER BY is_announcement DESC, id DESC
             LIMIT 100",
            &[&contest_id, &is_organizer, &principal.id()],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| ContestClarification {
                id: r.get(0),
                contest_id: r.get(1),
                author_id: r.get(2),
                problem_id: r.get(3),
                is_announcement: r.get(4),
                question: r.get(5),
                answer: r.get(6),
                answered_by: r.get(7),
                answered_at: r.get(8),
                is_public: r.get(9),
                created_at: r.get(10),
            })
            .collect())
    }

    pub fn create_contest_clarification(
        &mut self,
        principal: &Principal,
        contest_id: &str,
        problem_id: Option<&str>,
        question: &str,
        is_announcement: bool,
    ) -> Result<ContestClarification> {
        let body = question.trim();
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || body.is_empty()
            || body.len() > MAX_TEXT_BYTES
            || body.contains('\0')
        {
            return Err(ClarificationError::InvalidInput.into());
        }
        let clean_problem = problem_id
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if clean_problem.is_some_and(|p| p.len() > 256 || p.contains('\0')) {
            return Err(ClarificationError::InvalidInput.into());
        }
        let is_teacher = principal.role() == Role::Teacher;
        let access = self.client.query_opt(
            "SELECT ($2 AND organizer_id = $3) AS is_organizer,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations r
                        WHERE r.contest_id = c.contest_id AND r.learner_id = $3
                    ) AS registered
             FROM public.codenexus_v2_contests c
             WHERE c.contest_id = $1",
            &[&contest_id, &is_teacher, &principal.id()],
        )?;
        let Some(access) = access else {
            return Err(ClarificationError::NotFound.into());
        };
        let is_organizer: bool = access.get(0);
        let registered: bool = access.get(1);
        if is_announcement {
            if !is_organizer {
                return Err(ClarificationError::Forbidden.into());
            }
        } else if !registered && !is_organizer {
            return Err(ClarificationError::Forbidden.into());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let row = self.client.query_one(
            "INSERT INTO public.codenexus_v2_contest_clarifications
                 (contest_id, author_id, problem_id, is_announcement, question, is_public, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             RETURNING id, contest_id, author_id, problem_id, is_announcement, question,
                       answer, answered_by, answered_at, is_public, created_at",
            &[
                &contest_id,
                &principal.id(),
                &clean_problem,
                &is_announcement,
                &body,
                &is_announcement,
                &now,
            ],
        )?;
        Ok(ContestClarification {
            id: row.get(0),
            contest_id: row.get(1),
            author_id: row.get(2),
            problem_id: row.get(3),
            is_announcement: row.get(4),
            question: row.get(5),
            answer: row.get(6),
            answered_by: row.get(7),
            answered_at: row.get(8),
            is_public: row.get(9),
            created_at: row.get(10),
        })
    }

    pub fn reply_contest_clarification(
        &mut self,
        principal: &Principal,
        contest_id: &str,
        clarification_id: i64,
        answer: &str,
        is_public: bool,
    ) -> Result<ContestClarification> {
        let reply = answer.trim();
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || reply.is_empty()
            || reply.len() > MAX_TEXT_BYTES
            || reply.contains('\0')
        {
            return Err(ClarificationError::InvalidInput.into());
        }
        if principal.role() != Role::Teacher {
            return Err(ClarificationError::Forbidden.into());
        }
        let is_organizer: Option<bool> = self
            .client
            .query_opt(
                "SELECT organizer_id = $2 FROM public.codenexus_v2_contests WHERE contest_id = $1",
                &[&contest_id, &principal.id()],
            )?
            .map(|r| r.get(0));
        match is_organizer {
            None => return Err(ClarificationError::NotFound.into()),
            Some(false) => return Err(ClarificationError::Forbidden.into()),
            Some(true) => {}
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let row = self
            .client
            .query_opt(
                "UPDATE public.codenexus_v2_contest_clarifications
                 SET answer = $3, answered_by = $4, answered_at = $5, is_public = $6
                 WHERE id = $1 AND contest_id = $2
                 RETURNING id, contest_id, author_id, problem_id, is_announcement, question,
                           answer, answered_by, answered_at, is_public, created_at",
                &[
                    &clarification_id,
                    &contest_id,
                    &reply,
                    &principal.id(),
                    &now,
                    &is_public,
                ],
            )?
            .ok_or(ClarificationError::NotFound)?;
        Ok(ContestClarification {
            id: row.get(0),
            contest_id: row.get(1),
            author_id: row.get(2),
            problem_id: row.get(3),
            is_announcement: row.get(4),
            question: row.get(5),
            answer: row.get(6),
            answered_by: row.get(7),
            answered_at: row.get(8),
            is_public: row.get(9),
            created_at: row.get(10),
        })
    }
}
