use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};

use super::{language_id, Principal, Result, Store};
use crate::ide::{Language, MAX_SOURCE_BYTES};

pub enum PracticeReceipt {
    Queued(String),
    Unpublished,
    Conflict,
    Invalid,
    LanguageDisabled,
}

impl Store {
    /// A retry key belongs to one owner. PostgreSQL chooses the first receipt time.
    pub fn submit_public_practice(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        key: &str,
        language: Language,
        source: &str,
    ) -> Result<PracticeReceipt> {
        if !valid_input(problem, revision, key, source) {
            return Ok(PracticeReceipt::Invalid);
        }
        let owner = principal.id();
        let mut digest = Sha256::new();
        digest.update(owner.as_bytes());
        digest.update([0]);
        digest.update(key.as_bytes());
        let id = format!("practice-{}", URL_SAFE_NO_PAD.encode(digest.finalize()));
        let lang = language_id(language);
        let bytes = source.as_bytes();
        let statement = match &self.practice_insert {
            Some(statement) => statement.clone(),
            None => {
                let statement = self.client.prepare(PRACTICE_INSERT)?;
                self.practice_insert = Some(statement.clone());
                statement
            }
        };
        let receipt = self.client.query_one(
            &statement,
            &[&id, &owner, &problem, &revision, &bytes, &lang],
        )?;
        if !receipt.get::<_, bool>(0) {
            // A fresh snapshot observes the winner of any concurrent key collision.
            let existing = self.client.query_opt("SELECT learner_id=$2 AND problem_id=$3 AND revision=$4 AND source=$5
                AND language=$6 AND class_id IS NULL AND contest_id IS NULL FROM public.codenexus_v2_submissions WHERE id=$1",
                &[&id,&owner,&problem,&revision,&bytes,&lang])?;
            match existing {
                None if !receipt.get::<_, bool>(1) => return Ok(PracticeReceipt::LanguageDisabled),
                None => return Ok(PracticeReceipt::Unpublished),
                Some(row) if !row.get::<_, bool>(0) => return Ok(PracticeReceipt::Conflict),
                _ => {}
            }
        }
        Ok(PracticeReceipt::Queued(id))
    }
}

// The common path commits the submission and its language-specific task in one round trip.
const PRACTICE_INSERT: &str = "WITH inserted AS (
    INSERT INTO public.codenexus_v2_submissions (id, learner_id, problem_id, revision, received_at, source, language)
    SELECT $1,$2,problem_id,revision,floor(extract(epoch FROM statement_timestamp()))::bigint,$5,$6
    FROM public.codenexus_v2_visible_catalog WHERE problem_id=$3 AND revision=$4
      AND public.codenexus_v2_language_enabled($6)
    ON CONFLICT(id) DO NOTHING RETURNING id, language
), python_tasks AS (
    INSERT INTO public.codenexus_v2_tasks (submission_id) SELECT id FROM inserted WHERE language='python3'
), cpp_tasks AS (
    INSERT INTO public.codenexus_v2_cpp_tasks (submission_id) SELECT id FROM inserted WHERE language='cpp'
) SELECT EXISTS(SELECT 1 FROM inserted), public.codenexus_v2_language_enabled($6)";

pub(super) fn valid_input(problem: &str, revision: &str, key: &str, source: &str) -> bool {
    [problem, revision]
        .iter()
        .all(|v| !v.is_empty() && v.len() <= 256 && !v.contains('\0'))
        && valid_key_and_source(key, source)
}

pub(super) fn valid_key_and_source(key: &str, source: &str) -> bool {
    !(key.is_empty()
        || key.len() > 128
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        || source.trim().is_empty()
        || source.len() > MAX_SOURCE_BYTES)
}
