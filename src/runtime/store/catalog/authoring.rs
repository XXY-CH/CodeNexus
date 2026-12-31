use postgres::Transaction;
use serde::Serialize;

use super::{detail, validate_metadata, ProblemDetail, PublicProblem};
use crate::identity::{Principal, Role};
use crate::judging::SubmissionContext;
use crate::runtime::runner::ExecutionLimits;
use crate::runtime::store::{validate_judge_cases, Store};
use crate::runtime::{Result, Subtask, TestCase};

pub mod problem_similarity;

pub(crate) type ScopedProblemWithJudge = (ProblemDetail, Option<String>, Option<String>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProblemPublication {
    Scoped,
    PublicNow,
    /// Unix time in seconds according to the database clock.
    PublicAt(i64),
}

#[derive(Debug)]
pub enum AuthoringError {
    Invalid(&'static str),
    Missing(&'static str),
    Conflict(&'static str),
}

impl std::fmt::Display for AuthoringError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::Invalid(message) | Self::Missing(message) | Self::Conflict(message) => message,
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for AuthoringError {}

/// Private author response. Use `ProblemDetail` for learners.
#[derive(Serialize)]
pub struct DraftDetail {
    pub problem: ProblemDetail,
    pub hidden_cases: Vec<TestCase>,
    pub subtasks: Vec<Subtask>,
    pub checker_source: Option<String>,
    pub interactor_source: Option<String>,
}

#[derive(Serialize)]
pub struct TeacherRevision {
    pub revision: String,
    pub title: String,
    pub published: bool,
    pub public_at: Option<i64>,
}

pub(super) fn lock_problem(tx: &mut Transaction<'_>, problem: &str) -> Result<()> {
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 9471))",
        &[&problem],
    )?;
    Ok(())
}

fn require_teacher(principal: &Principal) -> Result<()> {
    if principal.role() != Role::Teacher {
        return Err("problem authoring requires a teacher".into());
    }
    Ok(())
}

fn lock_owner(tx: &mut Transaction<'_>, principal: &Principal, problem: &str) -> Result<()> {
    require_teacher(principal)?;
    lock_problem(tx, problem)?;
    if !is_owner(tx, principal, problem)? {
        return Err(AuthoringError::Missing("teacher does not own this problem").into());
    }
    Ok(())
}

fn is_owner(tx: &mut Transaction<'_>, principal: &Principal, problem: &str) -> Result<bool> {
    Ok(tx.query_opt(
        "SELECT 1 FROM public.codenexus_v2_problem_authors WHERE problem_id=$1 AND teacher_id=$2",
        &[&problem, &principal.id()],
    )?.is_some())
}

/// A new binding requires a public revision, ownership, or a trusted legacy grant.
#[derive(Debug)]
pub struct ProblemBindingUnavailable;

impl std::fmt::Display for ProblemBindingUnavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("problem revision is unavailable for publication")
    }
}

impl std::error::Error for ProblemBindingUnavailable {}

pub fn authorize_problem_binding(
    tx: &mut Transaction<'_>,
    principal: &Principal,
    problem: &str,
    revision: &str,
) -> Result<()> {
    authorize_problem_bindings(tx, principal, &[(problem, revision)])
}

/// Authorize a batch of `(problem_id, revision)` bindings in a single SQL query.
pub fn authorize_problem_bindings(
    tx: &mut Transaction<'_>,
    principal: &Principal,
    bindings: &[(&str, &str)],
) -> Result<()> {
    require_teacher(principal)?;
    if bindings.is_empty() {
        return Ok(());
    }
    if bindings
        .iter()
        .any(|(problem, revision)| problem.contains('\0') || revision.contains('\0'))
    {
        return Err(ProblemBindingUnavailable.into());
    }
    let mut unique = std::collections::BTreeSet::new();
    let mut problems = Vec::with_capacity(bindings.len());
    let mut revisions = Vec::with_capacity(bindings.len());
    for &(problem, revision) in bindings {
        if unique.insert((problem, revision)) {
            problems.push(problem);
            revisions.push(revision);
        }
    }
    let expected = i64::try_from(problems.len())?;
    let allowed: i64 = tx
        .query_one(
            "SELECT count(*) FROM unnest($1::text[], $2::text[]) AS req(problem_id, revision)
             JOIN public.codenexus_v2_problem_versions v
               ON v.problem_id = req.problem_id AND v.revision = req.revision
             LEFT JOIN public.codenexus_v2_problem_authors a
               ON a.problem_id = v.problem_id
             WHERE (
                 (a.teacher_id = $3 AND EXISTS (
                     SELECT FROM public.codenexus_v2_problem_statements s
                     WHERE s.problem_id = v.problem_id AND s.revision = v.revision
                 ))
                 OR (a.teacher_id IS NULL AND EXISTS (
                     SELECT FROM public.codenexus_v2_legacy_problem_grants g
                     WHERE g.problem_id = v.problem_id AND g.revision = v.revision AND g.teacher_id = $3
                 ))
                 OR EXISTS (
                     SELECT FROM public.codenexus_v2_visible_catalog c
                     WHERE c.problem_id = v.problem_id AND c.revision = v.revision
                 )
             )",
            &[&problems, &revisions, &principal.id()],
        )?
        .get(0);
    if allowed != expected {
        return Err(ProblemBindingUnavailable.into());
    }
    Ok(())
}

impl Store {
    /// Trusted configuration for an individual legacy revision and teacher.
    pub fn set_legacy_problem_grant(
        &mut self,
        problem: &str,
        revision: &str,
        teacher: &str,
        granted: bool,
    ) -> Result<()> {
        let mut tx = self.client.transaction()?;
        lock_problem(&mut tx, problem)?;
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[&problem, &revision, &teacher];
        if granted {
            let count = tx.execute(
                "INSERT INTO public.codenexus_v2_legacy_problem_grants (problem_id,revision,teacher_id)
                 SELECT v.problem_id,v.revision,t.id FROM public.codenexus_v2_problem_versions v
                 JOIN public.codenexus_v2_accounts t ON t.id=$3 AND t.role='teacher' AND t.enabled
                 WHERE v.problem_id=$1 AND v.revision=$2 AND NOT EXISTS
                       (SELECT FROM public.codenexus_v2_problem_authors a WHERE a.problem_id=$1)
                 ON CONFLICT (problem_id,revision,teacher_id) DO UPDATE SET teacher_id=excluded.teacher_id",
                params,
            )?;
            if count != 1 {
                return Err("legacy revision or enabled teacher not found".into());
            }
        } else {
            tx.execute(
                "DELETE FROM public.codenexus_v2_legacy_problem_grants
                 WHERE problem_id=$1 AND revision=$2 AND teacher_id=$3",
                params,
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// An owner can save a draft with an empty statement or zero hidden cases.
    pub fn save_problem_draft(
        &mut self,
        principal: &Principal,
        problem: PublicProblem<'_>,
        cases: &[TestCase],
    ) -> Result<()> {
        self.save_problem_draft_with_limits(principal, problem, cases, ExecutionLimits::default())
    }

    pub fn save_problem_draft_with_limits(
        &mut self,
        principal: &Principal,
        problem: PublicProblem<'_>,
        cases: &[TestCase],
        limits: ExecutionLimits,
    ) -> Result<()> {
        self.save_problem_draft_with_scoring(principal, problem, cases, limits, &[])
    }

    pub fn save_problem_draft_with_scoring(
        &mut self,
        principal: &Principal,
        problem: PublicProblem<'_>,
        cases: &[TestCase],
        limits: ExecutionLimits,
        subtasks: &[Subtask],
    ) -> Result<()> {
        self.save_problem_draft_full(
            principal,
            problem,
            cases,
            limits,
            subtasks,
            crate::runtime::IoMode::Stdio,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_problem_draft_full(
        &mut self,
        principal: &Principal,
        problem: PublicProblem<'_>,
        cases: &[TestCase],
        limits: ExecutionLimits,
        subtasks: &[Subtask],
        io_mode: crate::runtime::IoMode,
        io_filename: Option<&str>,
    ) -> Result<()> {
        require_teacher(principal)?;
        let clean_io_filename = crate::runtime::validate_io_config(io_mode, io_filename)
            .map_err(|_| AuthoringError::Invalid("invalid file I/O configuration"))?;
        crate::runtime::subtasks::validate_subtasks(subtasks, cases.len())
            .map_err(|_| AuthoringError::Invalid("invalid subtasks"))?;
        validate_metadata(&problem, true)
            .map_err(|_| AuthoringError::Invalid("invalid public problem metadata"))?;
        validate_judge_cases(cases)
            .map_err(|_| AuthoringError::Invalid("invalid hidden test cases"))?;
        let mut tx = self.client.transaction()?;
        lock_problem(&mut tx, problem.problem_id)?;
        tx.execute("INSERT INTO public.codenexus_v2_problem_authors (problem_id,teacher_id)
            SELECT $1,$2 WHERE NOT EXISTS (SELECT FROM public.codenexus_v2_problem_versions WHERE problem_id=$1)
            ON CONFLICT(problem_id) DO NOTHING", &[&problem.problem_id,&principal.id()])?;
        let samples = serde_json::to_value(problem.samples)?;
        let difficulty = serde_json::to_value(problem.difficulty)?;
        let cases = serde_json::to_value(cases)?;
        let subtasks = serde_json::to_value(subtasks)?;
        let statement = if problem.statement.trim().is_empty() {
            ""
        } else {
            problem.statement
        };
        let io_mode_str = io_mode.as_str();
        let saved = tx.execute("INSERT INTO public.codenexus_v2_problem_drafts
            (problem_id,revision,title,statement,difficulty,tags,samples,cases,time_limit_ms,memory_limit_mib,subtasks,io_mode,io_filename,time_policy)
            SELECT $1,$2,$3,$4,$5,$6,$7,$8,$10,$11,$12,$13,$14,$15 FROM public.codenexus_v2_problem_authors a
            WHERE a.problem_id=$1 AND a.teacher_id=$9 AND NOT EXISTS
               (SELECT FROM public.codenexus_v2_problem_versions WHERE problem_id=$1 AND revision=$2)
            ON CONFLICT(problem_id,revision) DO UPDATE SET title=excluded.title,
            statement=excluded.statement,difficulty=excluded.difficulty,tags=excluded.tags,
            samples=excluded.samples,cases=excluded.cases,time_limit_ms=excluded.time_limit_ms,
            memory_limit_mib=excluded.memory_limit_mib,subtasks=excluded.subtasks,
            io_mode=excluded.io_mode,io_filename=excluded.io_filename,time_policy=excluded.time_policy",
            &[
                &problem.problem_id, &problem.revision, &problem.title, &statement,
                &difficulty.as_str(), &problem.tags, &samples, &cases, &principal.id(),
                &i32::try_from(limits.time_ms())?, &i32::try_from(limits.memory_mib())?, &subtasks,
                &io_mode_str, &clean_io_filename, &limits.time_policy_name(),
            ],
        )?;
        if saved != 1 {
            return Err(if is_owner(&mut tx, principal, problem.problem_id)? {
                AuthoringError::Conflict("revision already published")
            } else {
                AuthoringError::Missing("problem is unavailable")
            }
            .into());
        }
        tx.commit()?;
        Ok(())
    }

    pub fn replace_draft_testdata(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        cases: &[TestCase],
        subtasks: &[Subtask],
    ) -> Result<()> {
        require_teacher(principal)?;
        crate::runtime::subtasks::validate_subtasks(subtasks, cases.len())
            .map_err(|_| AuthoringError::Invalid("invalid subtasks"))?;
        validate_judge_cases(cases)
            .map_err(|_| AuthoringError::Invalid("invalid hidden test cases"))?;
        let cases_json = serde_json::to_value(cases)?;
        let subtasks_json = serde_json::to_value(subtasks)?;
        let mut tx = self.client.transaction()?;
        lock_owner(&mut tx, principal, problem)?;
        let changed = tx.execute(
            "UPDATE public.codenexus_v2_problem_drafts
             SET cases = $3, subtasks = $4
             WHERE problem_id = $1 AND revision = $2",
            &[&problem, &revision, &cases_json, &subtasks_json],
        )?;
        if changed != 1 {
            if tx
                .query_opt(
                    "SELECT 1 FROM public.codenexus_v2_problem_versions WHERE problem_id=$1 AND revision=$2",
                    &[&problem, &revision],
                )?
                .is_some()
            {
                return Err(AuthoringError::Conflict("revision already published").into());
            }
            return Err(AuthoringError::Missing("editable draft not found").into());
        }
        tx.commit()?;
        Ok(())
    }

    pub fn problem_draft(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
    ) -> Result<Option<DraftDetail>> {
        require_teacher(principal)?;
        let row = self.client.query_opt(
            "SELECT d.problem_id,revision,title,difficulty,tags,statement,samples,time_limit_ms,memory_limit_mib,cases,checker_source,interactor_source,subtasks,io_mode,io_filename,answer_only,time_policy
             FROM public.codenexus_v2_problem_drafts d JOIN public.codenexus_v2_problem_authors a USING(problem_id)
             WHERE d.problem_id=$1 AND revision=$2 AND a.teacher_id=$3",
            &[&problem, &revision, &principal.id()],
        )?;
        row.as_ref().map(author_detail).transpose()
    }

    /// Replace the draft's judge mode in a single owner-locked transaction.
    pub fn set_draft_judge(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        checker: Option<&str>,
        interactor: Option<&str>,
    ) -> Result<()> {
        self.set_draft_judge_mode(principal, problem, revision, checker, interactor, false)
    }

    pub fn set_draft_judge_mode(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        checker: Option<&str>,
        interactor: Option<&str>,
        answer_only: bool,
    ) -> Result<()> {
        if (checker.is_some() && interactor.is_some())
            || (answer_only && interactor.is_some())
            || checker.or(interactor).is_some_and(|source| {
                source.trim().is_empty()
                    || source.len() > crate::ide::MAX_SOURCE_BYTES
                    || source.contains('\0')
            })
        {
            return Err(AuthoringError::Invalid("invalid judge configuration").into());
        }
        let mut tx = self.client.transaction()?;
        lock_owner(&mut tx, principal, problem)?;
        let changed = tx.execute(
            "UPDATE public.codenexus_v2_problem_drafts
             SET checker_source=$3, interactor_source=$4, answer_only=$5
             WHERE problem_id=$1 AND revision=$2",
            &[&problem, &revision, &checker, &interactor, &answer_only],
        )?;
        if changed != 1 {
            if tx.query_opt(
                "SELECT 1 FROM public.codenexus_v2_problem_versions WHERE problem_id=$1 AND revision=$2",
                &[&problem, &revision],
            )?.is_some() {
                return Err(AuthoringError::Conflict("revision already published").into());
            }
            return Err(AuthoringError::Missing("editable draft not found").into());
        }
        tx.commit()?;
        Ok(())
    }

    /// Attach a trusted Python checker to this draft. `None` restores text judging.
    pub fn set_draft_checker(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        source: Option<&str>,
    ) -> Result<()> {
        if source.is_some_and(|s| {
            s.trim().is_empty() || s.len() > crate::ide::MAX_SOURCE_BYTES || s.contains('\0')
        }) {
            return Err("invalid checker source".into());
        }
        let mut tx = self.client.transaction()?;
        lock_owner(&mut tx, principal, problem)?;
        if tx.execute("UPDATE public.codenexus_v2_problem_drafts SET checker_source=$3 WHERE problem_id=$1 AND revision=$2", &[&problem,&revision,&source])? != 1 { return Err("editable draft not found".into()); }
        tx.commit()?;
        Ok(())
    }

    /// Configure an isolated Python interactor implementing
    /// `interact(problem_input, expected, send_line, read_line) -> bool`.
    pub fn set_draft_interactor(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        source: Option<&str>,
    ) -> Result<()> {
        if source.is_some_and(|s| {
            s.trim().is_empty() || s.len() > crate::ide::MAX_SOURCE_BYTES || s.contains('\0')
        }) {
            return Err("invalid interactor source".into());
        }
        let mut tx = self.client.transaction()?;
        lock_owner(&mut tx, principal, problem)?;
        if tx.execute("UPDATE public.codenexus_v2_problem_drafts SET interactor_source=$3 WHERE problem_id=$1 AND revision=$2", &[&problem,&revision,&source])? != 1 {return Err("editable draft not found".into());}
        tx.commit()?;
        Ok(())
    }

    /// Reopen a released revision with its judge package when preparing the next draft.
    pub fn authored_problem_version(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
    ) -> Result<Option<DraftDetail>> {
        require_teacher(principal)?;
        let row = self.client.query_opt(
            "SELECT s.problem_id,s.revision,s.title,s.difficulty,s.tags,s.statement,s.samples,v.time_limit_ms,v.memory_limit_mib,v.cases,v.checker_source,v.interactor_source,v.subtasks,v.io_mode,v.io_filename,v.answer_only,v.time_policy
             FROM public.codenexus_v2_problem_statements s
             JOIN public.codenexus_v2_problem_authors a USING(problem_id)
             JOIN public.codenexus_v2_problem_versions v USING(problem_id,revision)
             WHERE s.problem_id=$1 AND s.revision=$2 AND a.teacher_id=$3",
            &[&problem, &revision, &principal.id()],
        )?;
        row.as_ref().map(author_detail).transpose()
    }

    /// Use the last returned ID as the next cursor.
    pub fn authored_problem_ids(
        &mut self,
        principal: &Principal,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Vec<String>> {
        require_teacher(principal)?;
        if !(1..=100).contains(&limit) {
            return Err("problem limit must be 1..100".into());
        }
        let rows = self.client.query(
            "SELECT problem_id FROM public.codenexus_v2_problem_authors
             WHERE teacher_id=$1 AND ($2::text IS NULL OR problem_id COLLATE \"C\">$2)
             ORDER BY problem_id COLLATE \"C\" LIMIT $3",
            &[&principal.id(), &after, &i64::from(limit)],
        )?;
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }

    /// Publish the statement and judge package atomically. Later edits use a new revision.
    pub fn publish_problem_draft(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        visibility: ProblemPublication,
    ) -> Result<()> {
        let mut tx = self.client.transaction()?;
        lock_owner(&mut tx, principal, problem)?;
        let cases = tx.execute("INSERT INTO public.codenexus_v2_problem_versions (problem_id,revision,cases,time_limit_ms,memory_limit_mib,checker_source,interactor_source,subtasks,io_mode,io_filename,answer_only,time_policy)
            SELECT problem_id,revision,cases,time_limit_ms,memory_limit_mib,checker_source,interactor_source,subtasks,io_mode,io_filename,answer_only,time_policy FROM public.codenexus_v2_problem_drafts
            WHERE problem_id=$1 AND revision=$2 AND btrim(statement) <> '' AND jsonb_array_length(cases)>0",
            &[&problem,&revision])?;
        if cases != 1 {
            // A retry after a successful commit can acknowledge the existing publication,
            // without moving its release time or overriding a subsequent visibility change.
            let row = tx.query_opt(
                "SELECT public_at IS NULL, public_at <= statement_timestamp(),
                        extract(epoch from public_at)::double precision
                 FROM public.codenexus_v2_problem_statements WHERE problem_id=$1 AND revision=$2",
                &[&problem, &revision],
            )?;
            if row.as_ref().is_some_and(|r| match visibility {
                ProblemPublication::Scoped => r.get(0),
                ProblemPublication::PublicNow => r.get::<_, Option<bool>>(1) == Some(true),
                ProblemPublication::PublicAt(t) => r.get::<_, Option<f64>>(2) == Some(t as f64),
            }) {
                return Ok(());
            }
            if row.is_none()
                && tx.query_opt(
                    "SELECT 1 FROM public.codenexus_v2_problem_drafts WHERE problem_id=$1 AND revision=$2",
                    &[&problem, &revision],
                )?.is_none()
            {
                return Err(AuthoringError::Missing("editable draft not found").into());
            }
            return Err(AuthoringError::Conflict(
                "publish requires a draft with a statement and hidden cases",
            )
            .into());
        }
        tx.execute("INSERT INTO public.codenexus_v2_problem_statements
            (problem_id,revision,title,statement,difficulty,tags,samples)
            SELECT problem_id,revision,title,statement,difficulty,tags,samples FROM public.codenexus_v2_problem_drafts
            WHERE problem_id=$1 AND revision=$2", &[&problem,&revision])?;
        update_visibility(&mut tx, problem, revision, visibility)?;
        tx.execute(
            "DELETE FROM public.codenexus_v2_problem_drafts WHERE problem_id=$1 AND revision=$2",
            &[&problem, &revision],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Change the public practice release time of an immutable revision. Class/contest pins survive.
    pub fn set_problem_publication(
        &mut self,
        principal: &Principal,
        problem: &str,
        revision: &str,
        visibility: ProblemPublication,
    ) -> Result<()> {
        let mut tx = self.client.transaction()?;
        lock_owner(&mut tx, principal, problem)?;
        update_visibility(&mut tx, problem, revision, visibility)?;
        tx.commit()?;
        Ok(())
    }

    pub fn teacher_problem_revisions(
        &mut self,
        principal: &Principal,
        problem: &str,
        after_revision: Option<&str>,
        limit: u16,
    ) -> Result<Vec<TeacherRevision>> {
        require_teacher(principal)?;
        if !(1..=100).contains(&limit) {
            return Err("revision limit must be 1..100".into());
        }
        let rows=self.client.query("SELECT r.revision,r.title,r.published, floor(extract(epoch from r.public_at))::bigint
            FROM public.codenexus_v2_problem_authors a JOIN (
              SELECT problem_id,revision,title,false AS published,NULL::timestamptz AS public_at FROM public.codenexus_v2_problem_drafts
              UNION ALL SELECT problem_id,revision,title,true,public_at FROM public.codenexus_v2_problem_statements
            ) r USING(problem_id) WHERE a.teacher_id=$1 AND a.problem_id=$2 AND ($3::text IS NULL OR r.revision COLLATE \"C\">$3)
            ORDER BY r.revision COLLATE \"C\" LIMIT $4", &[&principal.id(),&problem,&after_revision,&i64::from(limit)])?;
        Ok(rows
            .into_iter()
            .map(|r| TeacherRevision {
                revision: r.get(0),
                title: r.get(1),
                published: r.get(2),
                public_at: r.get(3),
            })
            .collect())
    }

    /// Resolve the audience and exact pinned revision in one database snapshot.
    pub fn scoped_problem(
        &mut self,
        principal: &Principal,
        scope: &SubmissionContext,
        problem: &str,
    ) -> Result<Option<ProblemDetail>> {
        if problem.is_empty() || problem.contains('\0') {
            return Ok(None);
        }
        let teacher = principal.role() == Role::Teacher;
        let row = match scope {
            SubmissionContext::PublicPractice => return self.public_problem(problem),
            SubmissionContext::ClassAssignment {
                class_id,
                assignment_id,
            } => {
                if class_id.contains('\0') || assignment_id.contains('\0') {
                    return Ok(None);
                }
                self.client.query_opt(
                    "SELECT s.problem_id, s.revision, s.title, s.difficulty, s.tags, s.statement, s.samples,
                            v.time_limit_ms, v.memory_limit_mib, v.io_mode, v.io_filename, v.answer_only, v.time_policy
                     FROM public.codenexus_v2_scoped_statements s
                     JOIN public.codenexus_v2_problem_versions v USING(problem_id,revision)
                     JOIN public.codenexus_v2_core_proj_assignments a USING(problem_id,revision)
                     WHERE s.problem_id=$1 AND a.class_id=$2 AND a.assignment_id=$3
                       AND (( $5 AND $4=ANY(a.teachers)) OR (NOT $5 AND $4=ANY(a.students)))",
                    &[&problem, class_id, assignment_id, &principal.id(), &teacher],
                )?
            }
            SubmissionContext::Contest { contest_id } => {
                if contest_id.contains('\0') {
                    return Ok(None);
                }
                self.client.query_opt(
                    "SELECT s.problem_id, s.revision, s.title, s.difficulty, s.tags, s.statement, s.samples,
                            v.time_limit_ms, v.memory_limit_mib, v.io_mode, v.io_filename, v.answer_only, v.time_policy
                     FROM public.codenexus_v2_scoped_statements s
                     JOIN public.codenexus_v2_problem_versions v USING(problem_id,revision)
                     JOIN public.codenexus_v2_visible_contest_problems($2,$3,$4) p USING(problem_id,revision)
                     WHERE s.problem_id=$1",
                    &[&problem, contest_id, &principal.id(), &teacher],
                )?
            }
        };
        row.as_ref().map(detail).transpose()
    }

    /// Resolve a scoped problem along with its custom judge sources in one query.
    pub(crate) fn scoped_problem_with_judge(
        &mut self,
        principal: &Principal,
        scope: &SubmissionContext,
        problem: &str,
    ) -> Result<Option<ScopedProblemWithJudge>> {
        if problem.is_empty() || problem.contains('\0') {
            return Ok(None);
        }
        let teacher = principal.role() == Role::Teacher;
        let row = match scope {
            SubmissionContext::PublicPractice => self.client.query_opt(
                "SELECT c.problem_id, c.revision, c.title, c.difficulty, c.tags, c.statement, c.samples,
                        v.time_limit_ms, v.memory_limit_mib, v.checker_source, v.interactor_source,
                        v.io_mode, v.io_filename, v.answer_only, v.time_policy
                 FROM public.codenexus_v2_visible_catalog c
                 JOIN public.codenexus_v2_problem_versions v USING(problem_id,revision)
                 WHERE c.problem_id=$1",
                &[&problem],
            )?,
            SubmissionContext::ClassAssignment {
                class_id,
                assignment_id,
            } => {
                if class_id.contains('\0') || assignment_id.contains('\0') {
                    return Ok(None);
                }
                self.client.query_opt(
                    "SELECT s.problem_id, s.revision, s.title, s.difficulty, s.tags, s.statement, s.samples,
                            v.time_limit_ms, v.memory_limit_mib, v.checker_source, v.interactor_source,
                            v.io_mode, v.io_filename, v.answer_only, v.time_policy
                     FROM public.codenexus_v2_scoped_statements s
                     JOIN public.codenexus_v2_problem_versions v USING(problem_id,revision)
                     JOIN public.codenexus_v2_core_proj_assignments a USING(problem_id,revision)
                     WHERE s.problem_id=$1 AND a.class_id=$2 AND a.assignment_id=$3
                       AND (( $5 AND $4=ANY(a.teachers)) OR (NOT $5 AND $4=ANY(a.students)))",
                    &[&problem, class_id, assignment_id, &principal.id(), &teacher],
                )?
            }
            SubmissionContext::Contest { contest_id } => {
                if contest_id.contains('\0') {
                    return Ok(None);
                }
                self.client.query_opt(
                    "SELECT s.problem_id, s.revision, s.title, s.difficulty, s.tags, s.statement, s.samples,
                            v.time_limit_ms, v.memory_limit_mib, v.checker_source, v.interactor_source,
                            v.io_mode, v.io_filename, v.answer_only, v.time_policy
                     FROM public.codenexus_v2_scoped_statements s
                     JOIN public.codenexus_v2_problem_versions v USING(problem_id,revision)
                     JOIN public.codenexus_v2_visible_contest_problems($2,$3,$4) p USING(problem_id,revision)
                     WHERE s.problem_id=$1",
                    &[&problem, contest_id, &principal.id(), &teacher],
                )?
            }
        };
        row.as_ref()
            .map(|r| Ok((detail(r)?, r.get(9), r.get(10))))
            .transpose()
    }
}

fn author_detail(row: &postgres::Row) -> Result<DraftDetail> {
    Ok(DraftDetail {
        problem: detail(row)?,
        hidden_cases: serde_json::from_value(row.get(9))?,
        subtasks: serde_json::from_value(row.get("subtasks"))?,
        checker_source: row.get("checker_source"),
        interactor_source: row.get("interactor_source"),
    })
}

fn update_visibility(
    tx: &mut Transaction<'_>,
    problem: &str,
    revision: &str,
    visibility: ProblemPublication,
) -> Result<()> {
    let at = match visibility {
        ProblemPublication::PublicAt(t) if (0..=253_402_300_799).contains(&t) => Some(t),
        ProblemPublication::PublicAt(_) => {
            return Err(AuthoringError::Invalid("public release time is out of range").into())
        }
        _ => None,
    };
    let now = visibility == ProblemPublication::PublicNow;
    let updated = tx.execute("UPDATE public.codenexus_v2_problem_statements SET public_at =
        CASE WHEN $3 THEN COALESCE(LEAST(public_at, statement_timestamp()), statement_timestamp()) ELSE to_timestamp($4::bigint::double precision) END
        WHERE problem_id=$1 AND revision=$2", &[&problem,&revision,&now,&at])?;
    if updated != 1 {
        return Err(AuthoringError::Missing("published problem revision not found").into());
    }
    Ok(())
}
