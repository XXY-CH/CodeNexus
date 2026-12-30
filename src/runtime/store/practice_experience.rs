//! Core IDE workbench persistence: cross-device cloud code drafts and custom code templates.
//! Wrong book & knowledge mastery live exclusively in `codenexus-learning`.

use serde::{Deserialize, Serialize};

use super::{Result, Store};
use crate::ide::Language;
use crate::identity::Principal;

const MAX_DRAFT_BYTES: usize = 64 * 1024;
const MAX_DRAFTS_PER_ACCOUNT: i64 = 200;
const MAX_TEMPLATE_BYTES: usize = 32 * 1024;
const MAX_TEMPLATES_PER_ACCOUNT: i64 = 50;
const MAX_TEMPLATE_NAME_CHARS: usize = 120;
const MAX_SCOPE_KEY_BYTES: usize = 256;
const MAX_PROBLEM_ID_BYTES: usize = 256;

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

impl Store {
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
}
