use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};

use super::{language_id, practice, Principal, Result, StmtKey, Store};
use crate::{ide::Language, identity::Role};

#[derive(Debug, PartialEq, Eq)]
pub enum ContestSubmissionReceipt {
    Queued {
        id: String,
        received_at_us: i64,
        official: bool,
    },
    NotFound,
    Conflict,
    Invalid,
    LanguageDisabled,
}

impl Store {
    /// Accept a registered student's submission against the contest's pinned problem version.
    /// A retry key belongs to one participant in one contest, across problems and phases.
    #[allow(clippy::too_many_arguments)]
    pub fn submit_contest(
        &mut self,
        principal: &Principal,
        contest_id: &str,
        problem_id: &str,
        revision: &str,
        key: &str,
        language: Language,
        source: &str,
    ) -> Result<ContestSubmissionReceipt> {
        use ContestSubmissionReceipt::{Conflict, Invalid, LanguageDisabled, NotFound, Queued};
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || !practice::valid_input(problem_id, revision, key, source)
        {
            return Ok(Invalid);
        }
        if principal.role() != Role::Student {
            return Ok(NotFound);
        }

        let mut random = [0; 16];
        OsRng.try_fill_bytes(&mut random)?;
        let id = format!("contest-{}", URL_SAFE_NO_PAD.encode(random));
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &contest_id,
            &principal.id(),
            &key,
            &problem_id,
            &revision,
            &language_id(language),
            &source.as_bytes(),
            &id,
        ];
        let stmt = self.prepare_cached(
            StmtKey::SubmitContest,
            include_str!("contest_submission.sql"),
        )?;
        let inserted = self.client.query_one(&stmt, params)?;
        if let Some(received_at_us) = inserted.get::<_, Option<i64>>("received_at_us") {
            return Ok(Queued {
                id,
                received_at_us,
                official: inserted.get("official"),
            });
        }
        if !inserted.get::<_, bool>("eligible") {
            return Ok(NotFound);
        }

        // A fresh snapshot observes the winner of any concurrent insert.
        let existing = self.client.query_opt(
            "SELECT id, contest_received_at_us, contest_official,
                    problem_id = $4 AND revision = $5 AND language = $6 AND source = $7 AS identical
             FROM public.codenexus_v2_submissions
             WHERE contest_id = $1 AND learner_id = $2 AND contest_request_key = $3",
            &params[..7],
        )?;
        Ok(match existing {
            Some(row) if row.get("identical") => Queued {
                id: row.get(0),
                received_at_us: row.get(1),
                official: row.get(2),
            },
            Some(_) => Conflict,
            None if inserted.get::<_, bool>("problem_matches")
                && !inserted.get::<_, bool>("language_enabled") =>
            {
                LanguageDisabled
            }
            None => NotFound,
        })
    }
}
