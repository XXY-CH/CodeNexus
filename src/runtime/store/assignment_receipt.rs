use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};

use super::{language_id, practice, Principal, Result, Store};
use crate::{ide::Language, identity::Role};

#[derive(Debug, PartialEq, Eq)]
pub enum AssignmentReceipt {
    Queued(String),
    NotFound,
    Conflict,
    Invalid,
    LanguageDisabled,
    DeadlinePassed,
}

impl Store {
    /// Accept a formal submission against the published assignment and its frozen roster.
    pub fn submit_assignment(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
        key: &str,
        language: Language,
        source: &str,
    ) -> Result<AssignmentReceipt> {
        if [class_id, assignment_id]
            .iter()
            .any(|id| id.is_empty() || id.contains('\0'))
            || !practice::valid_key_and_source(key, source)
        {
            return Ok(AssignmentReceipt::Invalid);
        }
        if principal.role() != Role::Student {
            return Ok(AssignmentReceipt::NotFound);
        }

        let mut random = [0; 16];
        OsRng.try_fill_bytes(&mut random)?;
        let id = format!("assignment-{}", URL_SAFE_NO_PAD.encode(random));
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &class_id,
            &assignment_id,
            &principal.id(),
            &key,
            &language_id(language),
            &source.as_bytes(),
            &id,
        ];
        let inserted = self.client.query_one(
            "WITH eligible AS (
                SELECT class_id, assignment_id, problem_id, revision,
                       floor(extract(epoch FROM statement_timestamp()))::bigint AS received_at,
                       allow_late, deadline
                FROM public.codenexus_v2_assignments
                WHERE class_id = $1 AND assignment_id = $2 AND $3 = ANY(students)
             ), inserted AS (
                INSERT INTO public.codenexus_v2_submissions
                    (class_id, assignment_id, learner_id, assignment_request_key, language,
                     source, id, problem_id, revision, received_at)
                SELECT class_id, assignment_id, $3, $4, $5, $6, $7, problem_id, revision, received_at
                FROM eligible
                WHERE (allow_late OR received_at <= deadline)
                  AND public.codenexus_v2_language_enabled($5)
                ON CONFLICT (class_id, assignment_id, learner_id, assignment_request_key)
                    WHERE assignment_request_key IS NOT NULL DO NOTHING
                RETURNING id, language
             ), python_tasks AS (
                 INSERT INTO public.codenexus_v2_tasks (submission_id)
                 SELECT id FROM inserted WHERE language = 'python3'
             ), cpp_tasks AS (
                 INSERT INTO public.codenexus_v2_cpp_tasks (submission_id)
                 SELECT id FROM inserted WHERE language = 'cpp'
             ) SELECT EXISTS (SELECT FROM inserted),
                      EXISTS (SELECT FROM eligible WHERE NOT allow_late AND received_at > deadline)",
            params,
        )?;
        if inserted.get(0) {
            return Ok(AssignmentReceipt::Queued(id));
        }

        // A separate statement can see the committed winner of a concurrent insert.
        // An existing receipt takes precedence over the current language setting.
        let existing = self.client.query_opt(
            "SELECT s.id, s.language = $5 AND s.source = $6
             FROM public.codenexus_v2_assignments a
             LEFT JOIN public.codenexus_v2_submissions s
                ON s.class_id = a.class_id AND s.assignment_id = a.assignment_id
               AND s.learner_id = $3 AND s.assignment_request_key = $4
             WHERE a.class_id = $1 AND a.assignment_id = $2 AND $3 = ANY(a.students)",
            &params[..6],
        )?;
        Ok(match existing {
            None => AssignmentReceipt::NotFound,
            Some(row) => match row.get::<_, Option<String>>(0) {
                None if inserted.get(1) => AssignmentReceipt::DeadlinePassed,
                None => AssignmentReceipt::LanguageDisabled,
                Some(id) if row.get(1) => AssignmentReceipt::Queued(id),
                Some(_) => AssignmentReceipt::Conflict,
            },
        })
    }
}
