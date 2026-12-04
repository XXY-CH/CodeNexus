use postgres::{GenericClient, IsolationLevel};
use serde::{Deserialize, Serialize};

use super::{authorize_problem_binding, lock_problem, require_teacher, ProblemBindingUnavailable};
use crate::identity::Principal;
use crate::runtime::{store::Store, Result};
use crate::similarity::{Language, ReferenceSolution};

pub const MAX_REFERENCES: usize = 4;
pub const MAX_REFERENCE_BYTES: usize = 64 * 1024;
pub const MAX_REFERENCE_JSON: usize = MAX_REFERENCES * MAX_REFERENCE_BYTES * 6 + 4096;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedReference {
    pub language: Language,
    pub source: String,
}

impl SavedReference {
    pub fn as_reference(&self) -> ReferenceSolution<'_> {
        ReferenceSolution {
            language: self.language,
            source: &self.source,
        }
    }
}

pub fn valid_references(references: &[SavedReference]) -> bool {
    references.len() <= MAX_REFERENCES
        && references.iter().all(|reference| {
            reference.source.len() <= MAX_REFERENCE_BYTES
                && !reference.source.contains('\0')
                && !reference.source.trim().is_empty()
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionKey {
    pub problem_id: String,
    pub revision: String,
}

// Draft publication moves the revision between tables inside one transaction.
fn owned_references(
    client: &mut impl GenericClient,
    teacher: &Principal,
    key: &RevisionKey,
) -> Result<Option<Vec<SavedReference>>> {
    let row = client.query_opt(
        "SELECT r.reference_solutions
         FROM public.codenexus_v2_problem_authors a
         LEFT JOIN public.codenexus_v2_problem_references r
              ON r.problem_id=a.problem_id AND r.revision=$2
         WHERE a.problem_id=$1 AND a.teacher_id=$3 AND (
             EXISTS (SELECT FROM public.codenexus_v2_problem_drafts d
                     WHERE d.problem_id=$1 AND d.revision=$2)
             OR EXISTS (SELECT FROM public.codenexus_v2_problem_statements s
                        WHERE s.problem_id=$1 AND s.revision=$2)
         )",
        &[&key.problem_id, &key.revision, &teacher.id()],
    )?;
    row.map(|row| match row.get::<_, Option<serde_json::Value>>(0) {
        Some(value) => Ok(serde_json::from_value(value)?),
        None => Ok(Vec::new()),
    })
    .transpose()
}

impl Store {
    pub fn problem_references(
        &mut self,
        teacher: &Principal,
        key: &RevisionKey,
    ) -> Result<Option<Vec<SavedReference>>> {
        require_teacher(teacher)?;
        owned_references(&mut self.client, teacher, key)
    }

    pub fn replace_problem_references(
        &mut self,
        teacher: &Principal,
        key: &RevisionKey,
        references: &[SavedReference],
    ) -> Result<bool> {
        require_teacher(teacher)?;
        if !valid_references(references) {
            return Err("invalid reference solutions".into());
        }
        let mut tx = self.client.transaction()?;
        lock_problem(&mut tx, &key.problem_id)?;
        if owned_references(&mut tx, teacher, key)?.is_none() {
            return Ok(false);
        }
        if references.is_empty() {
            tx.execute(
                "DELETE FROM public.codenexus_v2_problem_references WHERE problem_id=$1 AND revision=$2",
                &[&key.problem_id, &key.revision],
            )?;
        } else {
            tx.execute(
                "INSERT INTO public.codenexus_v2_problem_references
                     (problem_id,revision,reference_solutions) VALUES ($1,$2,$3)
                 ON CONFLICT (problem_id,revision) DO UPDATE
                     SET reference_solutions=excluded.reference_solutions",
                &[
                    &key.problem_id,
                    &key.revision,
                    &serde_json::to_value(references)?,
                ],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn similarity_references(
        &mut self,
        teacher: &Principal,
        keys: [&RevisionKey; 2],
    ) -> Result<Option<[Vec<SavedReference>; 2]>> {
        require_teacher(teacher)?;
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let mut results = [Vec::new(), Vec::new()];
        for (key, result) in keys.into_iter().zip(&mut results) {
            if let Some(references) = owned_references(&mut tx, teacher, key)? {
                *result = references;
                continue;
            }
            if let Err(error) =
                authorize_problem_binding(&mut tx, teacher, &key.problem_id, &key.revision)
            {
                if error.is::<ProblemBindingUnavailable>() {
                    return Ok(None);
                }
                return Err(error);
            }
        }
        tx.commit()?;
        Ok(Some(results))
    }
}
