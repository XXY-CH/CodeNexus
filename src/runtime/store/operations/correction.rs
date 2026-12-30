use super::{
    authorize, validate_rejudge_key, OperationError, OperationScope, Principal, Result, Store,
};

#[derive(Debug, Clone, Copy)]
pub enum CorrectionContext<'a> {
    Practice,
    Assignment {
        class_id: &'a str,
        assignment_id: &'a str,
    },
    Contest {
        contest_id: &'a str,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct CorrectionRequest<'a> {
    pub context: CorrectionContext<'a>,
    pub problem_id: &'a str,
    pub original_revision: &'a str,
    pub expected_judge_revision: &'a str,
    pub judge_revision: &'a str,
    pub key: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionOutcome {
    Requeued { submissions: i64 },
    AlreadyRequested { submissions: i64 },
    NotFound,
    RevisionChanged,
}

impl Store {
    pub fn rejudge_with_correction(
        &mut self,
        actor: &Principal,
        scope: OperationScope<'_>,
        request: CorrectionRequest<'_>,
    ) -> Result<CorrectionOutcome> {
        validate_rejudge_key(request.key)?;
        let (kind, scope_id, assignment_id, scope_exists, receipt_filter) = match request.context {
            CorrectionContext::Practice => (
                "practice", "", "",
                "SELECT 1 WHERE $3='' AND $4='' AND (
                    EXISTS (SELECT 1 FROM public.codenexus_v2_visible_catalog WHERE problem_id=$1 AND revision=$2)
                    OR EXISTS (SELECT 1 FROM public.codenexus_v2_problem_statements
                        WHERE problem_id=$1 AND revision=$2 AND public_at<=statement_timestamp())
                    OR EXISTS (SELECT 1 FROM public.codenexus_v2_submissions
                        WHERE problem_id=$1 AND revision=$2 AND class_id IS NULL AND contest_id IS NULL)
                )",
                "s.class_id IS NULL AND s.contest_id IS NULL AND $3='' AND $4=''",
            ),
            CorrectionContext::Assignment { class_id, assignment_id } => (
                "assignment", class_id, assignment_id,
                "SELECT 1 FROM public.codenexus_v2_core_proj_assignments WHERE problem_id=$1 AND revision=$2 AND class_id=$3 AND assignment_id=$4",
                "s.class_id=$3 AND s.assignment_id=$4",
            ),
            CorrectionContext::Contest { contest_id } => (
                "contest", contest_id, "",
                "SELECT 1 FROM public.codenexus_v2_contest_problems WHERE problem_id=$1 AND revision=$2 AND contest_id=$3 AND $4=''",
                "s.contest_id=$3 AND $4=''",
            ),
        };
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(postgres::IsolationLevel::ReadCommitted)
            .start()?;
        let school_prefix = authorize(&mut tx, actor, scope)?;
        if let Some(prefix) = &school_prefix {
            if kind != "assignment" || !scope_id.starts_with(prefix) {
                return Ok(CorrectionOutcome::NotFound);
            }
        }

        // Serialize reuse of the key even when competing requests name different problems.
        tx.query_one(
            "SELECT pg_advisory_xact_lock(1229603929, hashtext($1 || ':' || $2))",
            &[&actor.id(), &request.key],
        )?;
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &actor.id(),
            &request.key,
            &kind,
            &scope_id,
            &assignment_id,
            &request.problem_id,
            &request.original_revision,
            &request.expected_judge_revision,
            &request.judge_revision,
        ];
        if let Some(row) = tx.query_opt(
            "SELECT requeued, (scope,scope_id,assignment_id,problem_id,original_revision,previous_revision,judge_revision)
                      = ($3,$4,$5,$6,$7,$8,$9)
             FROM public.codenexus_v2_correction_requests WHERE operator_id=$1 AND request_key=$2",
            params,
        )? {
            if !row.get::<_, bool>(1) {
                return Err(OperationError::CorrectionKeyConflict.into());
            }
            return Ok(CorrectionOutcome::AlreadyRequested { submissions: row.get(0) });
        }
        // Enqueue takes a shared lock on this problem before selecting its judge revision.
        tx.query_one(
            "SELECT pg_advisory_xact_lock(1229603928, hashtext($1))",
            &[&request.problem_id],
        )?;
        let receipt_params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &request.problem_id,
            &request.original_revision,
            &scope_id,
            &assignment_id,
        ];
        if tx.query_opt(scope_exists, receipt_params)?.is_none() {
            return Ok(CorrectionOutcome::NotFound);
        }
        let effective: String = tx.query_one(
            "SELECT coalesce((SELECT judge_revision FROM public.codenexus_v2_judge_corrections
             WHERE scope=$1 AND scope_id=$2 AND assignment_id=$3 AND problem_id=$4 AND original_revision=$5), $5)",
            &params[2..7],
        )?.get(0);
        if effective != request.expected_judge_revision {
            return Ok(CorrectionOutcome::RevisionChanged);
        }
        if effective == request.judge_revision {
            return Err(OperationError::SameCorrectionRevision.into());
        }
        if tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_problem_versions WHERE problem_id=$1 AND revision=$2
             AND ($3 OR revision=$4
                  OR EXISTS (SELECT 1 FROM public.codenexus_v2_problem_authors WHERE problem_id=$1 AND teacher_id=$5)
                  OR (NOT EXISTS (SELECT 1 FROM public.codenexus_v2_problem_authors WHERE problem_id=$1)
                      AND EXISTS (SELECT 1 FROM public.codenexus_v2_legacy_problem_grants
                                  WHERE problem_id=$1 AND revision=$2 AND teacher_id=$5))
                  OR EXISTS (SELECT 1 FROM public.codenexus_v2_problem_statements
                             WHERE problem_id=$1 AND revision=$2 AND public_at<=statement_timestamp())
                  OR EXISTS (SELECT 1 FROM public.codenexus_v2_visible_catalog WHERE problem_id=$1 AND revision=$2))",
            &[&request.problem_id, &request.judge_revision, &school_prefix.is_none(),
              &request.original_revision, &actor.id()],
        )?.is_none() {
            return Ok(CorrectionOutcome::NotFound);
        }

        let filter = format!("s.problem_id=$1 AND s.revision=$2 AND {receipt_filter}");
        let tables = ["public.codenexus_v2_tasks", "public.codenexus_v2_cpp_tasks"];
        // Lock both queues before resetting either. Result triggers also lock
        // contest rows, so no task lock can be acquired after firing a trigger.
        for table in tables {
            tx.query_one(
                &format!(
                    "SELECT count(*) FROM (SELECT 1 FROM {table} t
                          JOIN public.codenexus_v2_submissions s ON s.id=t.submission_id
                          WHERE {filter} ORDER BY t.submission_id FOR UPDATE OF t) locked"
                ),
                receipt_params,
            )?;
        }
        tx.execute(
            "INSERT INTO public.codenexus_v2_correction_requests
             (operator_id,request_key,scope,scope_id,assignment_id,problem_id,original_revision,previous_revision,judge_revision,requeued)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,0)",
            params,
        )?;
        let mut requeued = 0;
        for table in tables {
            requeued += tx.execute(
                &format!(
                    "WITH audited AS (
                         INSERT INTO public.codenexus_v2_correction_attempts
                           (operator_id,request_key,submission_id,previous_attempt,previous_result,previous_partial_score)
                         SELECT $5,$6,t.submission_id,t.attempt,t.result,t.partial_score FROM {table} t
                         JOIN public.codenexus_v2_submissions s ON s.id=t.submission_id WHERE {filter}
                         RETURNING submission_id,previous_attempt,previous_result
                     ), revoked AS (
                         INSERT INTO public.codenexus_v2_outbox(event_type,submission_id,attempt,payload)
                         SELECT $7,submission_id,previous_attempt,
                                jsonb_build_object('submission_id',submission_id,'attempt',previous_attempt)
                         FROM audited WHERE previous_result IS NOT NULL
                     ), faults AS (
                         INSERT INTO public.codenexus_v2_judge_faults(submission_id,attempt,reason,recorded_at)
                         SELECT submission_id,previous_attempt,'unspecified',NULL FROM audited
                         WHERE previous_result='\"system_error\"'::jsonb ON CONFLICT DO NOTHING
                     )
                     UPDATE {table} t SET result=NULL,partial_score=NULL,queued_at=clock_timestamp(),
                         lease_until=CASE WHEN attempt=0 THEN NULL ELSE '-infinity'::timestamptz END
                     FROM audited WHERE t.submission_id=audited.submission_id"
                ),
                &[&request.problem_id, &request.original_revision, &scope_id, &assignment_id,
                  &actor.id(), &request.key, &codenexus_contracts::SubmissionJudgmentRevokedV1::EVENT_TYPE],
            )?;
        }
        tx.execute(
            &format!(
                "UPDATE public.codenexus_v2_submissions s SET judge_revision=$5 WHERE {filter}"
            ),
            &[
                &request.problem_id,
                &request.original_revision,
                &scope_id,
                &assignment_id,
                &request.judge_revision,
            ],
        )?;
        tx.execute(
            "INSERT INTO public.codenexus_v2_judge_corrections
             (scope,scope_id,assignment_id,problem_id,original_revision,judge_revision)
             VALUES ($1,$2,$3,$4,$5,$6)
             ON CONFLICT (scope,scope_id,assignment_id,problem_id,original_revision)
             DO UPDATE SET judge_revision=excluded.judge_revision",
            &[
                &kind,
                &scope_id,
                &assignment_id,
                &request.problem_id,
                &request.original_revision,
                &request.judge_revision,
            ],
        )?;
        let submissions = i64::try_from(requeued)?;
        tx.execute(
            "UPDATE public.codenexus_v2_correction_requests SET requeued=$3 WHERE operator_id=$1 AND request_key=$2",
            &[&actor.id(), &request.key, &submissions],
        )?;
        tx.commit()?;
        Ok(CorrectionOutcome::Requeued { submissions })
    }
}
