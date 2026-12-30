use postgres::Transaction;
use serde::Serialize;
use serde_json::Value;

use super::{JudgeAttemptDetails, JudgeCaseRecord, Language, Principal, Result, RunResult, Store};

const REJUDGE_LOCK_PYTHON_SQL: &str =
    "SELECT attempt,result,partial_score FROM public.codenexus_v2_tasks WHERE submission_id=$1 FOR UPDATE";
const REJUDGE_LOCK_CPP_SQL: &str =
    "SELECT attempt,result,partial_score FROM public.codenexus_v2_cpp_tasks WHERE submission_id=$1 FOR UPDATE";
const REJUDGE_RESET_PYTHON_SQL: &str =
    "UPDATE public.codenexus_v2_tasks SET result=NULL, partial_score=NULL, queued_at=clock_timestamp(),
     lease_until=CASE WHEN attempt=0 THEN NULL ELSE '-infinity'::timestamptz END
     WHERE submission_id=$1";
const REJUDGE_RESET_CPP_SQL: &str =
    "UPDATE public.codenexus_v2_cpp_tasks SET result=NULL, partial_score=NULL, queued_at=clock_timestamp(),
     lease_until=CASE WHEN attempt=0 THEN NULL ELSE '-infinity'::timestamptz END
     WHERE submission_id=$1";
use crate::identity::Role;

mod correction;
pub use correction::{CorrectionContext, CorrectionOutcome, CorrectionRequest};

pub(super) fn rejudge_sql(language: Language) -> (&'static str, &'static str) {
    match language {
        Language::Python3 => (REJUDGE_LOCK_PYTHON_SQL, REJUDGE_RESET_PYTHON_SQL),
        _ => (REJUDGE_LOCK_CPP_SQL, REJUDGE_RESET_CPP_SQL),
    }
}

pub(super) fn reset_locked_task(
    tx: &mut Transaction<'_>,
    reset_sql: &str,
    id: &str,
    task: &postgres::Row,
) -> Result<()> {
    // The locked task remains authoritative after outbox archival.
    if task.get::<_, Option<Value>>(1).is_some() {
        super::outbox::record_revocation(tx, id, task.get(0))?;
    }
    // Expire the lease immediately. The next claim increments the attempt.
    tx.execute(reset_sql, &[&id])?;
    Ok(())
}

/// School grants apply to that school's classroom submissions. Site grants also
/// cover public practice and contests, which have no owning school in this store.
#[derive(Clone, Copy)]
pub enum OperationScope<'a> {
    School(&'a str),
    Site,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeFault {
    CheckerInfrastructure,
    InteractorInfrastructure,
    CompilerInfrastructure,
    ExecutionInfrastructure,
    Unspecified,
}

impl JudgeFault {
    fn code(self) -> &'static str {
        match self {
            Self::InteractorInfrastructure => "interactor_infrastructure",
            Self::CheckerInfrastructure => "checker_infrastructure",
            Self::CompilerInfrastructure => "compiler_infrastructure",
            Self::ExecutionInfrastructure => "execution_infrastructure",
            Self::Unspecified => "unspecified",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PrometheusSnapshot {
    pub queued_python: i64,
    pub running_python: i64,
    pub queued_compiled: i64,
    pub running_compiled: i64,
    pub finished_last_hour: i64,
    pub system_errors_last_hour: i64,
    pub active_sessions: i64,
}

#[derive(Debug, Serialize)]
pub struct JudgeFaultRecord {
    pub attempt: i64,
    pub reason: String,
    /// Unix seconds. Historical results from older workers have no recorded time.
    pub recorded_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct OperationalSubmission {
    pub submission_id: String,
    pub problem_id: String,
    pub revision: String,
    pub judge_revision: String,
    pub language: String,
    pub state: String,
    pub attempts: i64,
    pub result: Option<RunResult>,
    pub score_basis_points: Option<u16>,
    pub rejudge_count: i64,
    pub fault_count: i64,
    pub last_fault: Option<JudgeFaultRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub received_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cases: Option<Vec<JudgeCaseRecord>>,
}

#[derive(Debug, Serialize)]
pub struct OperationalHealth {
    pub queued_python: i64,
    pub running_python: i64,
    pub queued_cpp: i64,
    pub running_cpp: i64,
    pub finished_last_hour: i64,
    pub system_errors_last_hour: i64,
    pub enabled_languages: Vec<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum RejudgeOutcome {
    Requeued,
    AlreadyRequested,
    NotFound,
}

impl Store {
    /// Trusted provisioning only. No account is an operator by default.
    pub fn set_site_operator(&mut self, teacher_id: &str, enabled: bool) -> Result<()> {
        if enabled {
            self.client.query_opt(
                "INSERT INTO public.codenexus_v2_site_operators (teacher_id)
                 SELECT id FROM public.codenexus_v2_accounts WHERE id=$1 AND role='teacher' AND enabled
                 ON CONFLICT(teacher_id) DO UPDATE SET teacher_id=excluded.teacher_id RETURNING teacher_id",
                &[&teacher_id],
            )?.ok_or("site operations requires an enabled teacher account")?;
        } else {
            self.client.execute(
                "DELETE FROM public.codenexus_v2_site_operators WHERE teacher_id=$1",
                &[&teacher_id],
            )?;
        }
        Ok(())
    }

    /// Look up a receipt without exposing source, test input or student data.
    pub fn operational_submission(
        &mut self,
        actor: &Principal,
        scope: OperationScope<'_>,
        id: &str,
    ) -> Result<Option<OperationalSubmission>> {
        let mut tx = self.client.transaction()?;
        let prefix = authorize(&mut tx, actor, scope)?;
        if id.is_empty() || id.contains('\0') {
            tx.commit()?;
            return Ok(None);
        }
        let row = tx.query_opt(
            "SELECT s.problem_id, s.revision, s.language, t.attempt, t.result,
                    CASE WHEN t.result='\"system_error\"'::jsonb THEN 'system_error'
                         WHEN t.result IS NOT NULL THEN 'finished'
                         WHEN t.lease_until > statement_timestamp() THEN 'running' ELSE 'queued' END,
                    (SELECT count(*) FROM public.codenexus_v2_rejudges WHERE submission_id=s.id)
                    + (SELECT count(*) FROM public.codenexus_v2_correction_attempts WHERE submission_id=s.id),
                    (SELECT count(*) FROM public.codenexus_v2_judge_faults WHERE submission_id=s.id),
                    fault.attempt, fault.reason, floor(extract(epoch from fault.recorded_at))::bigint,
                    CASE WHEN t.result IS NULL OR t.result='\"system_error\"'::jsonb THEN NULL
                         WHEN t.result='\"accepted\"'::jsonb THEN 10000
                         ELSE coalesce(t.partial_score, 0) END,
                    coalesce(s.judge_revision, s.revision),
                    s.received_at,
                    jd.details
             FROM public.codenexus_v2_submissions s
             JOIN LATERAL (
                 SELECT attempt, lease_until, result, partial_score FROM public.codenexus_v2_tasks
                 WHERE s.language='python3' AND submission_id=s.id
                 UNION ALL
                 SELECT attempt, lease_until, result, partial_score FROM public.codenexus_v2_cpp_tasks
                 WHERE s.language<>'python3' AND submission_id=s.id
                 LIMIT 1
             ) t ON true
             LEFT JOIN LATERAL (SELECT attempt,reason,recorded_at FROM public.codenexus_v2_judge_faults
                 WHERE submission_id=s.id ORDER BY attempt DESC LIMIT 1) fault ON true
             LEFT JOIN public.codenexus_v2_judge_details jd
               ON jd.submission_id=s.id AND jd.attempt=t.attempt
             WHERE s.id=$1 AND ($2::text IS NULL OR starts_with(s.class_id,$2))",
            &[&id,&prefix])?;
        tx.commit()?;
        let Some(row) = row else { return Ok(None) };
        let result = row
            .try_get::<_, Option<Value>>(4)?
            .map(serde_json::from_value)
            .transpose()?;
        let attempts = row.get(3);
        let mut fault_count = row.get(7);
        let mut last_fault = row
            .get::<_, Option<i64>>(8)
            .map(|attempt| JudgeFaultRecord {
                attempt,
                reason: row.get(9),
                recorded_at: row.get(10),
            });
        // Pre-upgrade workers wrote the result but recorded no diagnostic.
        if result == Some(RunResult::SystemError)
            && last_fault.as_ref().map(|f| f.attempt) != Some(attempts)
        {
            fault_count += 1;
            last_fault = Some(JudgeFaultRecord {
                attempt: attempts,
                reason: JudgeFault::Unspecified.code().into(),
                recorded_at: None,
            });
        }
        let cases = row
            .try_get::<_, Option<Value>>(14)?
            .and_then(|v| serde_json::from_value::<JudgeAttemptDetails>(v).ok())
            .map(|d| d.cases);
        Ok(Some(OperationalSubmission {
            submission_id: id.into(),
            problem_id: row.get(0),
            revision: row.get(1),
            judge_revision: row.get(12),
            language: row.get(2),
            state: row.get(5),
            attempts,
            result,
            score_basis_points: row
                .try_get::<_, Option<i32>>(11)?
                .map(u16::try_from)
                .transpose()?,
            rejudge_count: row.get(6),
            fault_count,
            last_fault,
            received_at: row.try_get(13)?,
            cases,
        }))
    }

    pub fn operational_health(
        &mut self,
        actor: &Principal,
        scope: OperationScope<'_>,
    ) -> Result<OperationalHealth> {
        let mut tx = self.client.transaction()?;
        let _prefix = authorize(&mut tx, actor, scope)?;
        let row = tx.query_one(
            "SELECT
                (SELECT count(*) FROM public.codenexus_v2_tasks WHERE result IS NULL AND (lease_until IS NULL OR lease_until <= statement_timestamp())),
                (SELECT count(*) FROM public.codenexus_v2_tasks WHERE result IS NULL AND lease_until > statement_timestamp()),
                (SELECT count(*) FROM public.codenexus_v2_cpp_tasks WHERE result IS NULL AND (lease_until IS NULL OR lease_until <= statement_timestamp())),
                (SELECT count(*) FROM public.codenexus_v2_cpp_tasks WHERE result IS NULL AND lease_until > statement_timestamp()),
                (SELECT count(*) FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE t.result IS NOT NULL AND s.received_at >= floor(extract(epoch FROM statement_timestamp()))::bigint - 3600),
                (SELECT count(*) FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE t.result = '\"system_error\"'::jsonb AND s.received_at >= floor(extract(epoch FROM statement_timestamp()))::bigint - 3600)",
            &[],
        )?;
        tx.commit()?;
        let enabled_languages = self
            .enabled_judge_languages()?
            .into_iter()
            .map(str::to_owned)
            .collect();
        Ok(OperationalHealth {
            queued_python: row.get(0),
            running_python: row.get(1),
            queued_cpp: row.get(2),
            running_cpp: row.get(3),
            finished_last_hour: row.get(4),
            system_errors_last_hour: row.get(5),
            enabled_languages,
        })
    }

    /// Lightweight read-only queue & session telemetry snapshot for Prometheus `/metrics`.
    pub fn prometheus_snapshot(&mut self) -> Result<PrometheusSnapshot> {
        let row = self.client.query_one(
            "SELECT
                (SELECT count(*) FROM public.codenexus_v2_tasks WHERE result IS NULL AND (lease_until IS NULL OR lease_until <= statement_timestamp())),
                (SELECT count(*) FROM public.codenexus_v2_tasks WHERE result IS NULL AND lease_until > statement_timestamp()),
                (SELECT count(*) FROM public.codenexus_v2_cpp_tasks WHERE result IS NULL AND (lease_until IS NULL OR lease_until <= statement_timestamp())),
                (SELECT count(*) FROM public.codenexus_v2_cpp_tasks WHERE result IS NULL AND lease_until > statement_timestamp()),
                (SELECT count(*) FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE t.result IS NOT NULL AND s.received_at >= floor(extract(epoch FROM statement_timestamp()))::bigint - 3600),
                (SELECT count(*) FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE t.result = '\"system_error\"'::jsonb AND s.received_at >= floor(extract(epoch FROM statement_timestamp()))::bigint - 3600),
                (SELECT count(*) FROM public.codenexus_v2_sessions WHERE expires_at > statement_timestamp())",
            &[],
        )?;
        Ok(PrometheusSnapshot {
            queued_python: row.get(0),
            running_python: row.get(1),
            queued_compiled: row.get(2),
            running_compiled: row.get(3),
            finished_last_hour: row.get(4),
            system_errors_last_hour: row.get(5),
            active_sessions: row.get(6),
        })
    }

    /// Retry keys are scoped to one actor and submission. A replay after the
    /// worker has already finished keeps that new verdict intact.
    pub fn rejudge_submission(
        &mut self,
        actor: &Principal,
        scope: OperationScope<'_>,
        id: &str,
        key: &str,
    ) -> Result<RejudgeOutcome> {
        validate_rejudge_key(key)?;
        let mut tx = self.client.transaction()?;
        let prefix = authorize(&mut tx, actor, scope)?;
        if id.is_empty() || id.contains('\0') {
            tx.commit()?;
            return Ok(RejudgeOutcome::NotFound);
        }
        let submission = tx.query_opt(
            "SELECT language FROM public.codenexus_v2_submissions
             WHERE id=$1 AND ($2::text IS NULL OR starts_with(class_id,$2))",
            &[&id, &prefix],
        )?;
        let Some(row) = submission else {
            return Ok(RejudgeOutcome::NotFound);
        };
        let language =
            Language::from_id(row.get::<_, &str>(0)).ok_or("unknown submission language")?;
        let (lock_sql, reset_sql) = rejudge_sql(language);
        let task = tx.query_one(lock_sql, &[&id])?;
        let attempt: i64 = task.get(0);
        let previous: Option<Value> = task.get(1);
        let inserted = tx.execute(
            "INSERT INTO public.codenexus_v2_rejudges
             (submission_id,operator_id,request_key,previous_attempt,previous_result,previous_partial_score)
             VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING",
            &[&id, &actor.id(), &key, &attempt, &previous, &task.get::<_,Option<i16>>(2)],
        )?;
        if inserted == 0 {
            return Ok(RejudgeOutcome::AlreadyRequested);
        }
        if previous == Some(serde_json::to_value(RunResult::SystemError)?) {
            // Preserve a legacy worker failure across the requeue. Its original
            // timestamp was never recorded, so keep that fact explicit.
            tx.execute(
                "INSERT INTO public.codenexus_v2_judge_faults(submission_id,attempt,reason,recorded_at)
                 VALUES($1,$2,'unspecified',NULL) ON CONFLICT DO NOTHING",
                &[&id, &attempt],
            )?;
        }
        reset_locked_task(&mut tx, reset_sql, id, &task)?;
        tx.commit()?;
        Ok(RejudgeOutcome::Requeued)
    }
}

#[derive(Debug)]
pub enum OperationError {
    InvalidKey,
    AccessDenied,
    Forbidden,
    NotFound,
    InvalidInput(&'static str),
    SameCorrectionRevision,
    CorrectionKeyConflict,
}

impl std::fmt::Display for OperationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidKey => "invalid rejudge request key",
            Self::AccessDenied => "operations access denied",
            Self::Forbidden => "operations access forbidden",
            Self::NotFound => "operation target not found",
            Self::InvalidInput(code) => code,
            Self::SameCorrectionRevision => "correction requires a different judge revision",
            Self::CorrectionKeyConflict => {
                "correction request key already used with different parameters"
            }
        })
    }
}

impl std::error::Error for OperationError {}

fn validate_rejudge_key(key: &str) -> Result<()> {
    if key.is_empty()
        || key.len() > 128
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err(OperationError::InvalidKey.into());
    }
    Ok(())
}

pub(super) fn authorize(
    tx: &mut Transaction<'_>,
    actor: &Principal,
    scope: OperationScope<'_>,
) -> Result<Option<String>> {
    if actor.role() != Role::Teacher {
        return Err(OperationError::AccessDenied.into());
    }
    // Row locks serialize revocation or account disable with the operation.
    match scope {
        OperationScope::School(id) => {
            if id.trim().is_empty() || id.contains('\0') {
                return Err(OperationError::AccessDenied.into());
            }
            tx.query_opt(
                "SELECT 1 FROM public.codenexus_v2_school_admins g
                 JOIN public.codenexus_v2_accounts a ON a.id=g.teacher_id
                 WHERE g.school_id=$1 AND a.id=$2 AND a.role='teacher' AND a.enabled
                 FOR SHARE OF g,a",
                &[&id, &actor.id()],
            )?
            .ok_or(OperationError::AccessDenied)?;
            Ok(Some(format!("roster:{}:{}:", id.len(), id)))
        }
        OperationScope::Site => {
            tx.query_opt(
                "SELECT 1 FROM public.codenexus_v2_site_operators g
                 JOIN public.codenexus_v2_accounts a ON a.id=g.teacher_id
                 WHERE a.id=$1 AND a.role='teacher' AND a.enabled FOR SHARE OF g,a",
                &[&actor.id()],
            )?
            .ok_or(OperationError::AccessDenied)?;
            Ok(None)
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ComplianceAuditEntry {
    pub timestamp: i64,
    pub category: String,
    pub actor_id: String,
    pub target: String,
    pub summary: String,
    pub detail: String,
}

fn escape_csv_cell(raw: &str) -> String {
    let trimmed = raw.replace(['\r', '\n'], " ");
    let safe = if trimmed.starts_with(['=', '+', '-', '@', '\t']) {
        format!("'{trimmed}")
    } else {
        trimmed
    };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

pub fn format_compliance_audit_csv(entries: &[ComplianceAuditEntry]) -> String {
    let mut out = String::from("\u{FEFF}timestamp,category,actor_id,target,summary,detail\r\n");
    for e in entries {
        out.push_str(&format!(
            "{},{},{},{},{},{}\r\n",
            e.timestamp,
            escape_csv_cell(&e.category),
            escape_csv_cell(&e.actor_id),
            escape_csv_cell(&e.target),
            escape_csv_cell(&e.summary),
            escape_csv_cell(&e.detail),
        ));
    }
    out
}

impl Store {
    /// G3: Export unified chronological compliance audit log (site operators only).
    pub fn export_compliance_audit(
        &mut self,
        actor: &Principal,
        limit: i64,
    ) -> Result<Vec<ComplianceAuditEntry>> {
        let clamped = limit.clamp(1, 5000);
        let mut tx = self.client.transaction()?;
        authorize(&mut tx, actor, OperationScope::Site)?;
        let rows = tx.query(
            "WITH events AS (
                 SELECT floor(extract(epoch FROM created_at))::bigint AS ts,
                        'api_key_call'::text AS category,
                        account_id AS actor_id,
                        (method || ' ' || path) AS target,
                        ('HTTP ' || status_code::text || ' (' || scope || ')') AS summary,
                        ('key=' || key_id) AS detail
                 FROM public.codenexus_v2_api_key_audit
                 UNION ALL
                 SELECT floor(extract(epoch FROM requested_at))::bigint AS ts,
                        'submission_rejudge'::text AS category,
                        operator_id AS actor_id,
                        submission_id AS target,
                        ('attempt=' || previous_attempt::text) AS summary,
                        COALESCE(previous_result::text, '') AS detail
                 FROM public.codenexus_v2_rejudges
                 UNION ALL
                 SELECT floor(extract(epoch FROM requested_at))::bigint AS ts,
                        'revision_correction'::text AS category,
                        operator_id AS actor_id,
                        (problem_id || '@' || original_revision || '->' || judge_revision) AS target,
                        (scope || ':' || scope_id || ' requeued=' || requeued::text) AS summary,
                        ('prev=' || previous_revision) AS detail
                 FROM public.codenexus_v2_correction_requests
                 UNION ALL
                 SELECT COALESCE(resolved_at, created_at) AS ts,
                        'grade_appeal'::text AS category,
                        COALESCE(handled_by, learner_id) AS actor_id,
                        (class_id || '/' || assignment_id || '/' || learner_id) AS target,
                        ('status=' || status || COALESCE(' override_bp=' || override_score_bp::text, '')) AS summary,
                        COALESCE(NULLIF(teacher_reply, ''), reason) AS detail
                 FROM public.codenexus_v2_core_proj_grade_appeals
                 UNION ALL
                 SELECT COALESCE(resolved_at, created_at) AS ts,
                        'moderation'::text AS category,
                        COALESCE(handled_by, reporter_id) AS actor_id,
                        (target_kind || '#' || target_id::text) AS target,
                        ('status=' || status) AS summary,
                        COALESCE(NULLIF(action_taken, ''), reason) AS detail
                 FROM public.codenexus_v2_core_proj_content_reports
                 UNION ALL
                 SELECT created_at AS ts,
                        'announcement'::text AS category,
                        created_by AS actor_id,
                        (scope_kind || ':' || COALESCE(NULLIF(scope_id, ''), 'site')) AS target,
                        (severity || ' active=' || active::text) AS summary,
                        title AS detail
                 FROM public.codenexus_v2_core_proj_announcements
             )
             SELECT ts, category, actor_id, target, summary, detail
             FROM events
             ORDER BY ts DESC, category ASC
             LIMIT $1",
            &[&clamped],
        )?;
        tx.commit()?;
        Ok(rows
            .into_iter()
            .map(|r| ComplianceAuditEntry {
                timestamp: r.get(0),
                category: r.get(1),
                actor_id: r.get(2),
                target: r.get(3),
                summary: r.get(4),
                detail: r.get(5),
            })
            .collect())
    }
}

pub(super) fn record_fault(
    tx: &mut Transaction<'_>,
    id: &str,
    attempt: i64,
    reason: JudgeFault,
) -> Result<()> {
    tx.execute(
        "INSERT INTO public.codenexus_v2_judge_faults(submission_id,attempt,reason) VALUES($1,$2,$3)",
        &[&id, &attempt, &reason.code()],
    )?;
    Ok(())
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn compliance_audit_csv_neutralizes_formulas_and_includes_utf8_bom() {
        let csv = format_compliance_audit_csv(&[ComplianceAuditEntry {
            timestamp: 1700000000,
            category: "moderation".into(),
            actor_id: "teacher".into(),
            target: "discussion#42".into(),
            summary: "=HYPERLINK(\"http://evil\")".into(),
            detail: "line1\n\"quoted\"".into(),
        }]);
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("\"'=HYPERLINK(\"\"http://evil\"\")\""));
        assert!(csv.contains("\"line1 \"\"quoted\"\"\""));
    }
}
