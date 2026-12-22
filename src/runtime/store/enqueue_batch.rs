use std::collections::BTreeMap;

use super::{language_id, FormalSubmission, IsolationLevel, Result, Store, SubmissionContext};

const MAX_BATCH_SIZE: usize = 300;
pub(super) const SUBMISSION_CONFLICT: &str = "submission ID already exists with different data";

pub(super) fn require_public(formal: &FormalSubmission) -> Result<()> {
    if formal.submission().context() != &SubmissionContext::PublicPractice {
        return Err("the runtime requires a public-practice submission".into());
    }
    Ok(())
}

impl Store {
    /// Atomically enqueue up to 300 authorized public-practice submissions.
    pub fn enqueue_public_batch(&mut self, formals: &[&FormalSubmission]) -> Result<()> {
        if formals.len() > MAX_BATCH_SIZE {
            return Err(format!(
                "a submission batch must contain at most {MAX_BATCH_SIZE} entries"
            )
            .into());
        }
        if formals.is_empty() {
            return Ok(());
        }

        let mut unique = BTreeMap::new();
        for &formal in formals {
            require_public(formal)?;
            let submission = formal.submission();
            let payload = (
                submission.learner_id(),
                submission.problem_id(),
                formal.problem_revision(),
                submission.received_at(),
                formal.source().as_bytes(),
                language_id(formal.language()),
            );
            if let Some(previous) = unique.insert(submission.id(), payload) {
                if previous != payload {
                    return Err(SUBMISSION_CONFLICT.into());
                }
            }
        }

        let size = unique.len();
        let mut ids = Vec::with_capacity(size);
        let mut learners = Vec::with_capacity(size);
        let mut problems = Vec::with_capacity(size);
        let mut revisions = Vec::with_capacity(size);
        let mut times = Vec::with_capacity(size);
        let mut sources = Vec::with_capacity(size);
        let mut languages = Vec::with_capacity(size);
        for (id, (learner, problem, revision, time, source, language)) in unique {
            ids.push(id);
            learners.push(learner);
            problems.push(problem);
            revisions.push(revision);
            times.push(time);
            sources.push(source);
            languages.push(language);
        }
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &ids, &learners, &problems, &revisions, &times, &sources, &languages,
        ];
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        // All batches acquire conflicting submission IDs in the same order.
        let inserted: i64 = transaction
            .query_one(
                "WITH inserted AS (
                     INSERT INTO public.codenexus_v2_submissions
                         (id, learner_id, problem_id, revision, received_at, source, language)
                     SELECT * FROM unnest($1::text[], $2::text[], $3::text[], $4::text[],
                                          $5::bigint[], $6::bytea[], $7::text[])
                         AS input(id, learner, problem, revision, received_at, source, language)
                     WHERE public.codenexus_v2_language_enabled(language)
                     ORDER BY id COLLATE \"C\"
                     ON CONFLICT (id) DO NOTHING
                     RETURNING id, language
                 ), python_tasks AS (
                     INSERT INTO public.codenexus_v2_tasks (submission_id)
                     SELECT id FROM inserted WHERE language = 'python3'
                 ), cpp_tasks AS (
                     INSERT INTO public.codenexus_v2_cpp_tasks (submission_id)
                     SELECT id FROM inserted WHERE language <> 'python3'
                 )
                 SELECT count(*) FROM inserted",
                params,
            )?
            .get(0);
        if inserted != size as i64 {
            // A new snapshot sees conflicting rows committed while INSERT was waiting.
            let result = transaction
                .query_one(
                    "WITH checked AS (
                         SELECT stored.id IS NULL AS missing,
                            stored.learner_id <> input.learner_id
                            OR stored.problem_id <> input.problem_id
                            OR stored.revision <> input.revision
                            OR stored.received_at <> input.received_at
                            OR stored.source <> input.source
                            OR stored.language <> input.language
                            OR stored.class_id IS NOT NULL
                            OR stored.assignment_id IS NOT NULL
                            OR stored.contest_id IS NOT NULL AS conflict
                         FROM unnest($1::text[], $2::text[], $3::text[], $4::text[],
                                              $5::bigint[], $6::bytea[], $7::text[])
                             AS input(id, learner_id, problem_id, revision, received_at, source, language)
                         LEFT JOIN public.codenexus_v2_submissions AS stored USING (id)
                     )
                     SELECT EXISTS(SELECT 1 FROM checked WHERE conflict),
                            EXISTS(SELECT 1 FROM checked WHERE missing)",
                    params,
                )?;
            if result.get::<_, bool>(0) {
                return Err(SUBMISSION_CONFLICT.into());
            }
            if result.get::<_, bool>(1) {
                return Err(crate::ide::IdeError::LanguageDisabled.into());
            }
        }

        transaction.commit()?;
        Ok(())
    }
}
