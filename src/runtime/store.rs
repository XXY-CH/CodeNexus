use postgres::{Client, IsolationLevel, NoTls, Transaction};
use serde::Serialize;
use serde_json::Value;

use super::{runner::ExecutionLimits, Result, RunResult, TestCase};
use crate::ide::{FormalSubmission, Language, MAX_PUBLIC_SAMPLE_BYTES};
use crate::identity::Principal;
use crate::judging::SubmissionContext;

mod accounts;
pub mod catalog;
pub use catalog::{CatalogEntry, CatalogPage, ProblemDetail, PublicProblem};
mod collections;
pub use collections::{PersonalList, PersonalListsPage, ProblemShelf};
mod contest;
mod discovery;
pub use discovery::{CatalogFilter, PracticeProgress};
mod enqueue_batch;
mod history;
mod legacy_history;
pub use history::{HistoryCursor, HistoryEntry, HistoryPage};
pub use legacy_history::LegacyReceipt;
mod operations;
pub use operations::{
    JudgeFault, JudgeFaultRecord, OperationScope, OperationalSubmission, RejudgeOutcome,
};
mod poll;
mod practice;
mod practice_batch;
pub use practice::PracticeReceipt;
pub use practice_batch::{PracticeInput, MAX_PRACTICE_BATCH};
mod sample;
pub use sample::{CompletedSample, PreparedSample, SampleRequest};
mod submission_source;
pub use submission_source::SubmissionSource;
mod school;
pub use accounts::{Registration, Session};
pub use school::MyClass;
mod standings;
mod teaching;
pub use contest::{
    ContestDefinition, ContestFormat, ContestInfo, ContestListing, ContestOptions, ContestProblem,
    ContestProblemVersion, ContestRules, ContestScoreboard, ContestScoreboardRow,
};
pub use teaching::{
    AssignmentDefinition, AssignmentDetail, AssignmentGrade, AssignmentPage, AssignmentReport,
    AssignmentSubmissionSource, LearnerAssignmentReport,
};

pub const MAX_TEST_CASES: usize = 16;

pub struct Store {
    client: Client,
    standings: standings::StandingsCache,
    practice_insert: Option<postgres::Statement>,
    practice_batch: Option<postgres::Statement>,
}

pub struct Claim {
    pub submission_id: String,
    pub attempt: i64,
    pub language: Language,
    pub source: String,
    pub cases: Vec<TestCase>,
    pub subtasks: Vec<super::Subtask>,
    pub checker_source: Option<String>,
    pub interactor_source: Option<String>,
    pub limits: ExecutionLimits,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub submission_id: String,
    pub problem_id: String,
    pub revision: String,
    pub state: String,
    pub result: Option<RunResult>,
    pub score_basis_points: Option<u16>,
}

fn limits_from_row(row: &postgres::Row) -> Result<ExecutionLimits> {
    ExecutionLimits::new(
        row.try_get::<_, i32>("time_limit_ms")?.try_into()?,
        row.try_get::<_, i32>("memory_limit_mib")?.try_into()?,
    )
}

fn task_table(language: Language) -> &'static str {
    match language {
        Language::Python3 => "public.codenexus_v2_tasks",
        Language::Cpp => "public.codenexus_v2_cpp_tasks",
    }
}

fn language_id(language: Language) -> &'static str {
    match language {
        Language::Python3 => "python3",
        Language::Cpp => "cpp",
    }
}

impl Store {
    pub fn connect(url: &str) -> Result<Self> {
        Ok(Self {
            client: Client::connect(url, NoTls)?,
            standings: standings::StandingsCache::default(),
            practice_insert: None,
            practice_batch: None,
        })
    }

    pub fn init(&mut self) -> Result<()> {
        let mut transaction = self.client.transaction()?;
        // IF NOT EXISTS alone does not serialize concurrent DDL.
        transaction.query_one("SELECT pg_advisory_xact_lock(1129207346::bigint)", &[])?;
        transaction.batch_execute(include_str!("schema.sql"))?;
        transaction.batch_execute(include_str!("contest_scoreboard.sql"))?;
        transaction.batch_execute(include_str!("accounts.sql"))?;
        transaction.batch_execute(include_str!("school.sql"))?;
        transaction.batch_execute(include_str!("store/catalog/authoring.sql"))?;
        transaction.batch_execute(include_str!("store/legacy_history.sql"))?;
        transaction.batch_execute(include_str!("operations.sql"))?;
        transaction.batch_execute(include_str!("store/collections.sql"))?;
        transaction.batch_execute(include_str!("store/practice_evidence.sql"))?;
        transaction.commit()?;
        Ok(())
    }

    /// Publish an immutable version of a public-practice problem.
    pub fn publish(&mut self, problem: &str, revision: &str, cases: &[TestCase]) -> Result<()> {
        self.publish_judge_package(problem, revision, cases, ExecutionLimits::default(), &[])
    }

    /// Trusted package import. Cases, limits and scoring are immutable under a version.
    pub fn publish_judge_package(
        &mut self,
        problem: &str,
        revision: &str,
        cases: &[TestCase],
        limits: ExecutionLimits,
        subtasks: &[super::Subtask],
    ) -> Result<()> {
        super::subtasks::validate_subtasks(subtasks, cases.len())?;
        if problem.trim().is_empty() || revision.trim().is_empty() {
            return Err("problem and revision are required".into());
        }
        if cases.is_empty() || cases.len() > MAX_TEST_CASES {
            return Err(format!("a revision must have 1 to {MAX_TEST_CASES} test cases").into());
        }
        if cases.iter().any(|case| {
            case.input.len() > MAX_PUBLIC_SAMPLE_BYTES
                || case.expected.len() > MAX_PUBLIC_SAMPLE_BYTES
                || case.input.contains('\0')
                || case.expected.contains('\0')
        }) {
            return Err(
                "test case input and expected output must each fit in 64 KiB without NUL bytes"
                    .into(),
            );
        }
        let cases = serde_json::to_value(cases)?;
        let subtasks = serde_json::to_value(subtasks)?;
        let time_ms = i32::try_from(limits.time_ms())?;
        let memory_mib = i32::try_from(limits.memory_mib())?;
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        let inserted = transaction.execute(
            "INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases, time_limit_ms, memory_limit_mib, subtasks)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (problem_id, revision) DO NOTHING",
            &[&problem, &revision, &cases, &time_ms, &memory_mib, &subtasks],
        )?;
        if inserted == 0 {
            let identical: bool = transaction
                .query_one(
                    "SELECT cases = $3 AND time_limit_ms=$4 AND memory_limit_mib=$5 AND subtasks=$6 FROM public.codenexus_v2_problem_versions
                     WHERE problem_id = $1 AND revision = $2",
                    &[&problem, &revision, &cases, &time_ms, &memory_mib, &subtasks],
                )?
                .get(0);
            if !identical {
                return Err("problem revision already exists with different test cases".into());
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn enqueue(&mut self, formal: &FormalSubmission) -> Result<()> {
        enqueue_batch::require_public(formal)?;
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        Self::enqueue_in_scope(&mut transaction, formal, None, None, None)?;
        transaction.commit()?;
        Ok(())
    }

    fn enqueue_in_scope(
        transaction: &mut Transaction<'_>,
        formal: &FormalSubmission,
        class_id: Option<&str>,
        assignment_id: Option<&str>,
        contest: Option<contest::ContestReceipt<'_>>,
    ) -> Result<()> {
        let submission = formal.submission();
        let received_at = contest.map_or(submission.received_at(), |receipt| {
            receipt.received_at_us / 1_000_000
        });
        let language = formal.language();
        let contest_id = contest.map(|receipt| receipt.contest_id);
        let contest_official = contest.map(|receipt| receipt.official);
        let contest_received_at_us = contest.map(|receipt| receipt.received_at_us);
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &submission.id(),
            &submission.learner_id(),
            &submission.problem_id(),
            &formal.problem_revision(),
            &received_at,
            &formal.source().as_bytes(),
            &class_id,
            &assignment_id,
            &contest_id,
            &contest_official,
            &contest_received_at_us,
            &language_id(language),
        ];
        let inserted = transaction.execute(
            "INSERT INTO public.codenexus_v2_submissions
                 (id, learner_id, problem_id, revision, received_at, source, class_id, assignment_id,
                  contest_id, contest_official, contest_received_at_us, language)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) ON CONFLICT (id) DO NOTHING",
            params,
        )?;
        if inserted == 1 {
            transaction.execute(
                &format!(
                    "INSERT INTO {} (submission_id) VALUES ($1)",
                    task_table(language)
                ),
                &[&submission.id()],
            )?;
        } else {
            let identical: bool = transaction
                .query_one(
                    "SELECT learner_id = $2 AND problem_id = $3 AND revision = $4
                            AND ($9::text IS NOT NULL OR received_at = $5) AND source = $6
                            AND class_id IS NOT DISTINCT FROM $7
                            AND assignment_id IS NOT DISTINCT FROM $8
                            AND contest_id IS NOT DISTINCT FROM $9 AND language = $10
                     FROM public.codenexus_v2_submissions
                     WHERE id = $1",
                    &[&params[..9], &params[11..]].concat(),
                )?
                .get(0);
            if !identical {
                return Err(enqueue_batch::SUBMISSION_CONFLICT.into());
            }
        }
        Ok(())
    }

    pub fn claim(&mut self, lease_secs: i32) -> Result<Option<Claim>> {
        self.claim_for(Language::Python3, lease_secs)
    }

    pub fn claim_for(&mut self, language: Language, lease_secs: i32) -> Result<Option<Claim>> {
        if lease_secs <= 0 {
            return Err("lease duration must be positive".into());
        }
        let mut transaction = self.client.transaction()?;
        let table = task_table(language);
        let row = transaction.query_opt(
            &format!(
                "WITH next_task AS (
                 SELECT submission_id FROM {table}
                 WHERE result IS NULL
                   AND (lease_until IS NULL OR lease_until <= statement_timestamp())
                 ORDER BY queued_at, submission_id
                 LIMIT 1 FOR UPDATE SKIP LOCKED
             )
             UPDATE {table} AS task
             SET attempt = task.attempt + 1,
                 lease_until = clock_timestamp() + $1::integer * INTERVAL '1 second'
             FROM next_task, public.codenexus_v2_submissions AS submission
             JOIN public.codenexus_v2_problem_versions AS version
                 USING (problem_id, revision)
             WHERE task.submission_id = next_task.submission_id
               AND task.submission_id = submission.id
             RETURNING submission.id, task.attempt, submission.source, version.cases, version.time_limit_ms, version.memory_limit_mib, version.subtasks, version.checker_source, version.interactor_source"
            ),
            &[&lease_secs],
        )?;
        let claim = match row {
            Some(row) => Some(Claim {
                submission_id: row.get(0),
                attempt: row.get(1),
                language,
                source: String::from_utf8(row.get(2))?,
                cases: serde_json::from_value(row.get(3))?,
                limits: limits_from_row(&row)?,
                subtasks: serde_json::from_value(row.get("subtasks"))?,
                checker_source: row.get("checker_source"),
                interactor_source: row.get("interactor_source"),
            }),
            None => None,
        };
        if let Some(claim) = &claim {
            super::subtasks::validate_subtasks(&claim.subtasks, claim.cases.len())?;
        }
        transaction.commit()?;
        Ok(claim)
    }

    pub fn finish(&mut self, claim: &Claim, result: RunResult) -> Result<bool> {
        self.finish_with_fault(claim, result, None, JudgeFault::Unspecified, None)
    }

    /// Worker entry point for a failed infrastructure step. The reason is safe
    /// for the operations console and cannot contain hidden inputs or secrets.
    pub fn finish_system_error(&mut self, claim: &Claim, reason: JudgeFault) -> Result<bool> {
        self.finish_with_fault(claim, RunResult::SystemError, None, reason, None)
    }

    /// Persist the worker's partial credit and verdict together under its lease.
    pub fn finish_scored(&mut self, claim: &Claim, result: RunResult, points: u16) -> Result<bool> {
        if score(result) == Some(points) {
            return self.finish(claim, result);
        }
        if !(1..10_000).contains(&points)
            || !super::subtasks::reachable_partial_score(&claim.subtasks, points)
            || matches!(
                result,
                RunResult::Accepted | RunResult::SystemError | RunResult::CompilationError
            )
        {
            return Err("invalid score for the submission verdict".into());
        }
        self.finish_with_fault(
            claim,
            result,
            Some(i16::try_from(points)?),
            JudgeFault::Unspecified,
            None,
        )
    }

    pub fn finish_compilation_error(
        &mut self,
        claim: &Claim,
        diagnostic: &super::runner::CompilationDiagnostic,
    ) -> Result<bool> {
        self.finish_with_fault(
            claim,
            RunResult::CompilationError,
            None,
            JudgeFault::Unspecified,
            Some(diagnostic),
        )
    }

    fn finish_with_fault(
        &mut self,
        claim: &Claim,
        result: RunResult,
        partial: Option<i16>,
        reason: JudgeFault,
        diagnostic: Option<&super::runner::CompilationDiagnostic>,
    ) -> Result<bool> {
        let failed = result == RunResult::SystemError;
        let result = serde_json::to_value(result)?;
        let mut transaction = self.client.transaction()?;
        let table = task_table(claim.language);
        // Check the database clock after acquiring the lock, so waiting cannot extend a lease.
        let task = transaction.query_opt(
            &format!(
                "SELECT attempt, result, partial_score FROM {table}
             WHERE submission_id = $1 FOR UPDATE"
            ),
            &[&claim.submission_id],
        )?;
        let Some(task) = task else {
            return Ok(false);
        };
        if task.get::<_, i64>(0) != claim.attempt {
            return Ok(false);
        }
        if let Some(completed) = task.get::<_, Option<Value>>(1) {
            return Ok(completed == result && task.get::<_, Option<i16>>(2) == partial);
        }
        let updated = transaction.execute(
            &format!(
                "UPDATE {table} SET result = $3, lease_until = NULL, partial_score=$4
             WHERE submission_id = $1 AND attempt = $2 AND result IS NULL
               AND lease_until > clock_timestamp()"
            ),
            &[&claim.submission_id, &claim.attempt, &result, &partial],
        )?;
        if let Some(message) = diagnostic.filter(|_| updated == 1).map(|d| d.preview()) {
            transaction.execute("INSERT INTO public.codenexus_v2_compile_diagnostics (submission_id,attempt,message,truncated) VALUES($1,$2,$3,$4)", &[&claim.submission_id,&claim.attempt,&message.text.as_bytes(),&message.truncated])?;
        }
        if failed && updated == 1 {
            operations::record_fault(
                &mut transaction,
                &claim.submission_id,
                claim.attempt,
                reason,
            )?;
        }
        transaction.commit()?;
        Ok(updated == 1)
    }

    pub fn renew(&mut self, claim: &Claim, lease_secs: i32) -> Result<bool> {
        if lease_secs <= 0 {
            return Err("lease duration must be positive".into());
        }
        let mut transaction = self.client.transaction()?;
        let table = task_table(claim.language);
        let task = transaction.query_opt(
            &format!(
                "SELECT submission_id FROM {table}
             WHERE submission_id = $1 AND attempt = $2 AND result IS NULL FOR UPDATE"
            ),
            &[&claim.submission_id, &claim.attempt],
        )?;
        if task.is_none() {
            return Ok(false);
        }
        let updated = transaction.execute(
            &format!(
                "UPDATE {table}
             SET lease_until = GREATEST(lease_until,
                 clock_timestamp() + $3::integer * INTERVAL '1 second')
             WHERE submission_id = $1 AND attempt = $2 AND result IS NULL
               AND lease_until > clock_timestamp()"
            ),
            &[&claim.submission_id, &claim.attempt, &lease_secs],
        )?;
        transaction.commit()?;
        Ok(updated == 1)
    }

    pub fn status(&mut self, principal: &Principal, id: &str) -> Result<Option<Status>> {
        let row = self.client.query_opt(
            "SELECT submission.id, submission.problem_id, submission.revision,
                    CASE WHEN task.result IS NOT NULL THEN 'finished'
                         WHEN task.lease_until > statement_timestamp() THEN 'running'
                         ELSE 'queued' END,
                    task.result, task.score_basis_points
             FROM public.codenexus_v2_submissions AS submission
             JOIN public.codenexus_v2_all_tasks AS task ON task.submission_id = submission.id
             WHERE submission.id = $1 AND submission.learner_id = $2",
            &[&id, &principal.id()],
        )?;
        let Some(row) = row else {
            return Ok(None);
        };
        let result = row
            .get::<_, Option<Value>>(4)
            .map(serde_json::from_value)
            .transpose()?;
        let score_basis_points = row
            .try_get::<_, Option<i32>>(5)?
            .map(u16::try_from)
            .transpose()?;
        Ok(Some(Status {
            submission_id: row.get(0),
            problem_id: row.get(1),
            revision: row.get(2),
            state: row.get(3),
            result,
            score_basis_points,
        }))
    }

    pub fn public_solved_count(&mut self, principal: &Principal) -> Result<i64> {
        Ok(self.public_solved_by_difficulty(principal)?.values().sum())
    }
}

fn score(result: RunResult) -> Option<u16> {
    match result {
        RunResult::Accepted => Some(crate::judging::JudgeResult::FULL_SCORE),
        RunResult::SystemError => None,
        _ => Some(0),
    }
}
