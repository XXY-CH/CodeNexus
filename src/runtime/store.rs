use std::net::IpAddr;
use std::time::Duration;

use postgres::config::{Host, SslMode};
use postgres::{Client, IsolationLevel, NoTls, Statement, Transaction};
use serde::Serialize;
use serde_json::Value;

use super::{runner::ExecutionLimits, Result, RunResult, TestCase};
use crate::ide::{FormalSubmission, Language};
use crate::identity::Principal;
use crate::judging::SubmissionContext;

mod accounts;
mod ai_quota;
mod announcements;
pub use announcements::SiteAnnouncement;
mod api_keys;
pub use api_keys::{ApiKeyAuditEntry, ApiKeyError, ApiKeySummary, CreatedApiKey};
mod assignment_receipt;
pub use assignment_receipt::AssignmentReceipt;
pub mod catalog;
pub use catalog::{CatalogEntry, CatalogPage, ProblemDetail, PublicProblem};
mod clarifications;
pub use clarifications::{ClarificationError, ContestClarification};
mod community;
pub use community::{ActivityDay, PublicFeedError, PublicUserProfile, RecentPublicSubmission};
mod contest;
mod contest_advanced;
pub use contest_advanced::{
    ContestAdvancedError, ContestAppealRecord, ContestHackRecord, ContestRejudgeResult,
    ContestScoreboardReplay, ContestTeam, ContestTeamMember, ContestTeamsResponse, HackClaim,
    HackableTarget, ReplayEntrant, ReplayEvent,
};
mod contest_ratings;
pub use contest_ratings::{
    ContestRankingEntry, ContestRankingPage, ContestRatingHistoryItem, PersonalContestRating,
};
mod contest_submission;
pub use contest_submission::ContestSubmissionReceipt;
mod discovery;
pub use discovery::{catalog_page_from_rows, CatalogFilter, PracticeProgress};
mod enqueue_batch;
mod history;
mod intelligence;
pub use intelligence::{
    compute_error_clusters, normalize_compiler_signature, render_deterministic_review_kit_markdown,
    ErrorCluster, ErrorClusterReport, ErrorClusterSnapshotSet, ErrorClusterSummary,
    FailingStudentSnapshot, IntelligenceError, ProblemVariantItem, ProblemVariantsResponse,
    ReviewKitResponse, SourceProblemContext,
};
mod judge_details;
pub use judge_details::{CaseState, JudgeAttemptDetails, JudgeCaseRecord, JudgeGroupRecord};
mod legacy_history;
pub use history::{HistoryCursor, HistoryEntry, HistoryPage};
pub use legacy_history::{LegacyHistoryPage, LegacyReceipt};
mod migrations;
mod operations;
pub use operations::{
    format_compliance_audit_csv, ComplianceAuditEntry, CorrectionContext, CorrectionOutcome,
    CorrectionRequest, JudgeFault, JudgeFaultRecord, OperationError, OperationScope,
    OperationalHealth, OperationalSubmission, PrometheusSnapshot, RejudgeOutcome,
};
mod outbox;
mod plagiarism;
pub use codenexus_analysis::plagiarism::{
    compute_plagiarism_report, PlagiarismPair, PlagiarismScanReport, PlagiarismSnapshotSet,
};
pub use plagiarism::PlagiarismScope;
mod poll;
mod practice;
mod practice_batch;
mod practice_experience;
mod practice_rankings;
mod problem_codes;
pub use practice::PracticeReceipt;
pub use practice_batch::{PracticeInput, MAX_PRACTICE_BATCH};
pub use practice_experience::{CloudCodeDraft, CodeTemplate, PracticeExperienceError};
pub use practice_rankings::{PracticeRankingEntry, PracticeRankingPage, RankingPreferences};
pub use problem_codes::{format_problem_code, ProblemPrefix, MAX_ALLOCATE_BATCH};
mod sample;
pub use sample::{CompletedSample, CustomSampleRequest, PreparedSample, SampleRequest};
mod submission_source;
pub use submission_source::SubmissionSource;
mod school;
pub use accounts::{
    is_site_operator_for_client, session_principal_for_client, session_still_active_for_client,
    BatchAccountError, BatchAccountInput, BatchImportReport, CreatedAccountCredential,
    ManagedAccount, PasswordChangeError, Registration, Session, SitePolicy, ViewerPrivileges,
    MAX_BATCH_IMPORT_ACCOUNTS,
};
pub use outbox::{enqueue_notification_tx, generate_random_code};
pub use school::{my_classes_for_client, my_classes_from_table, MyClass, SchoolRosterError};
mod homework;
mod standings;
mod teaching;
mod tracks;
mod virtual_contests;
pub use contest::{
    AcmProblemStanding, ContestDefinition, ContestEligibility, ContestError, ContestFormat,
    ContestInfo, ContestListing, ContestOptions, ContestProblem, ContestProblemVersion,
    ContestRosterAudience, ContestRules, ContestScoreboard, ContestScoreboardRow,
};
pub use homework::{Homework, HomeworkDefinition, HomeworkProblem, HomeworkQuestion};
pub use teaching::{
    assignment_aggregate_for_client, assignment_grades_batch, decode_learner_report_at,
    AssignmentDefinition, AssignmentDetail, AssignmentGrade, AssignmentPage,
    AssignmentPublishError, AssignmentReport, AssignmentSubmissionSource, LearnerAssignmentReport,
};
pub use tracks::{detect_image_content_type, MediaAssetMeta, TrackMediaError, MAX_MEDIA_BYTES};
pub use virtual_contests::{VirtualContestError, VirtualContestSession};

pub const MAX_TEST_CASES: usize = 256;
pub const MAX_CASE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_PACKAGE_BYTES: usize = 128 * 1024 * 1024;

fn validate_judge_cases(cases: &[TestCase]) -> Result<()> {
    if cases.len() > MAX_TEST_CASES {
        return Err(format!("a revision supports up to {MAX_TEST_CASES} test cases").into());
    }
    let mut total_bytes = 0;
    for data in cases.iter().flat_map(|case| [&case.input, &case.expected]) {
        if data.len() > MAX_CASE_BYTES || data.contains('\0') {
            return Err(
                "test input and expected output must each fit in 16 MiB without NUL bytes".into(),
            );
        }
        total_bytes += data.len();
    }
    if total_bytes > MAX_PACKAGE_BYTES {
        return Err(
            "test input and expected output together must fit in 128 MiB per revision".into(),
        );
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum StmtKey {
    Status = 0,
    StatusBatch,
    ClaimPython,
    ClaimPythonStdio,
    ClaimCpp,
    ClaimCppStdio,
    ClaimDetail,
    ClaimCase,
    RenewPython,
    RenewCpp,
    PracticeInsert,
    PracticeBatch,
    PracticeReplay,
    SubmitAssignment,
    SubmitContest,
    PublicProblem,
    CatalogPage,
    PublicSolvedByDifficulty,
    PracticeRankings,
    RankingPreferences,
    HistoryOwn,
    HistoryOwnBefore,
    HistoryAssignment,
    HistoryAssignmentBefore,
    OwnSubmissionSource,
    OwnJudgeDetails,
    SampleResult,
    CompilationDiagnostic,
    Contests,
    ContestInfo,
    ContestProblems,
    LegacyHistoryPage,
    MyAssignmentsStudent,
    MyAssignmentsTeacher,
    AssignmentDetailStudent,
    AssignmentDetailTeacher,
    AssignmentSubmissionHistory,
    RegisterContest,
    ContestRankings,
    PersonalContestRating,
    PersonalContestRatingHistory,
}

impl StmtKey {
    const COUNT: usize = Self::PersonalContestRatingHistory as usize + 1;
}

pub struct Store {
    client: Client,
    standings: standings::StandingsCache,
    statements: [Option<Statement>; StmtKey::COUNT],
}

pub struct Claim {
    pub submission_id: String,
    pub attempt: i64,
    pub language: Language,
    pub source: String,
    pub case_count: usize,
    base_case_count: usize,
    contest_id: Option<String>,
    problem_id: String,
    revision: String,
    pub subtasks: Vec<super::Subtask>,
    pub checker_source: Option<String>,
    pub interactor_source: Option<String>,
    pub io_mode: super::IoMode,
    pub io_filename: Option<String>,
    pub answer_only: bool,
    pub limits: ExecutionLimits,
}

impl Claim {
    pub fn revision(&self) -> &str {
        &self.revision
    }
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
    let limits = ExecutionLimits::new(
        row.try_get::<_, i32>("time_limit_ms")?.try_into()?,
        row.try_get::<_, i32>("memory_limit_mib")?.try_into()?,
    )?;
    let policy = serde_json::from_value(serde_json::Value::String(row.try_get("time_policy")?))?;
    Ok(limits.with_time_policy(policy))
}

// Serialize per-account quota checks and replacements without requiring UPDATE
// row-lock privileges on codenexus_v2_accounts across least-privilege roles.
fn lock_account_writes(tx: &mut postgres::Transaction<'_>, account_id: &str) -> Result<()> {
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended('codenexus_account:' || $1, 0))",
        &[&account_id],
    )?;
    Ok(())
}

fn language_id(language: Language) -> &'static str {
    language.as_str()
}

const INSERT_PYTHON_TASK_SQL: &str =
    "INSERT INTO public.codenexus_v2_tasks (submission_id) VALUES ($1)";
const INSERT_CPP_TASK_SQL: &str =
    "INSERT INTO public.codenexus_v2_cpp_tasks (submission_id) VALUES ($1)";

const CLAIM_PYTHON_SQL: &str = "WITH next_task AS (
     SELECT submission_id FROM public.codenexus_v2_tasks
     WHERE result IS NULL
       AND (lease_until IS NULL OR lease_until <= statement_timestamp())
     ORDER BY queued_at, submission_id
     LIMIT 1 FOR UPDATE SKIP LOCKED
 )
 UPDATE public.codenexus_v2_tasks AS task
 SET attempt = task.attempt + 1,
     lease_until = clock_timestamp() + $1::integer * INTERVAL '1 second'
 FROM next_task
 WHERE task.submission_id = next_task.submission_id
 RETURNING task.submission_id, task.attempt";

// Restrict the lease itself so unsupported tasks stay available to a capable worker.
macro_rules! claim_stdio_sql {
    ($table:literal) => {
        concat!(
            "WITH next_task AS (
                SELECT t.submission_id FROM public.", $table, " t
                JOIN public.codenexus_v2_submissions s ON s.id = t.submission_id
                JOIN public.codenexus_v2_problem_versions v ON v.problem_id = s.problem_id
                  AND v.revision = COALESCE(s.judge_revision, s.revision)
                WHERE t.result IS NULL AND (t.lease_until IS NULL OR t.lease_until <= statement_timestamp())
                  AND s.language = $2
                  AND v.checker_source IS NULL AND v.interactor_source IS NULL
                  AND v.io_mode = 'stdio' AND NOT v.answer_only
                ORDER BY t.queued_at, t.submission_id
                LIMIT 1 FOR UPDATE OF t SKIP LOCKED
             )
             UPDATE public.", $table, " AS task
             SET attempt = task.attempt + 1,
                 lease_until = clock_timestamp() + $1::integer * INTERVAL '1 second'
             FROM next_task
             WHERE task.submission_id = next_task.submission_id
             RETURNING task.submission_id, task.attempt"
        )
    };
}

const CLAIM_PYTHON_STDIO_SQL: &str = claim_stdio_sql!("codenexus_v2_tasks");
const CLAIM_CPP_STDIO_SQL: &str = claim_stdio_sql!("codenexus_v2_cpp_tasks");

const CLAIM_CPP_SQL: &str = "WITH next_task AS (
     SELECT t.submission_id FROM public.codenexus_v2_cpp_tasks t
     JOIN public.codenexus_v2_submissions s ON s.id = t.submission_id
     WHERE t.result IS NULL
       AND (t.lease_until IS NULL OR t.lease_until <= statement_timestamp())
       AND s.language = $2
     ORDER BY t.queued_at, t.submission_id
     LIMIT 1 FOR UPDATE OF t SKIP LOCKED
 )
 UPDATE public.codenexus_v2_cpp_tasks AS task
 SET attempt = task.attempt + 1,
     lease_until = clock_timestamp() + $1::integer * INTERVAL '1 second'
 FROM next_task
 WHERE task.submission_id = next_task.submission_id
 RETURNING task.submission_id, task.attempt";

const CLAIM_DETAIL_SQL: &str =
    "SELECT submission.source, submission.contest_id, version.problem_id, version.revision,
        version.case_count,
        CASE WHEN submission.contest_id IS NOT NULL THEN (
            SELECT count(*)::integer FROM public.codenexus_v2_contest_hack_cases hc
            WHERE hc.contest_id = submission.contest_id
              AND hc.problem_id = version.problem_id
              AND hc.revision = version.revision
        ) ELSE 0 END AS hack_case_count,
        version.time_limit_ms, version.memory_limit_mib, version.subtasks,
        version.checker_source, version.interactor_source,
        version.io_mode, version.io_filename, version.answer_only, version.time_policy
 FROM public.codenexus_v2_submissions AS submission
 JOIN public.codenexus_v2_problem_versions AS version
   ON version.problem_id = submission.problem_id
  AND version.revision = COALESCE(submission.judge_revision, submission.revision)
 WHERE submission.id = $1";

const CLAIM_CASE_SQL: &str = "SELECT payload FROM public.codenexus_v2_judge_cases
 WHERE problem_id = $1 AND revision = $2 AND case_index = $3";

const FINISH_LOCK_PYTHON_SQL: &str =
    "SELECT attempt, result, partial_score FROM public.codenexus_v2_tasks
 WHERE submission_id = $1 FOR UPDATE";
const FINISH_LOCK_CPP_SQL: &str =
    "SELECT attempt, result, partial_score FROM public.codenexus_v2_cpp_tasks
 WHERE submission_id = $1 FOR UPDATE";

const FINISH_UPDATE_PYTHON_SQL: &str =
    "UPDATE public.codenexus_v2_tasks SET result = $3, lease_until = NULL, partial_score=$4
 WHERE submission_id = $1 AND attempt = $2 AND result IS NULL
   AND lease_until > clock_timestamp()";
const FINISH_UPDATE_CPP_SQL: &str =
    "UPDATE public.codenexus_v2_cpp_tasks SET result = $3, lease_until = NULL, partial_score=$4
 WHERE submission_id = $1 AND attempt = $2 AND result IS NULL
   AND lease_until > clock_timestamp()";

macro_rules! renew_task_sql {
    ($table:literal) => {
        concat!(
            "WITH locked AS MATERIALIZED (
                SELECT submission_id, lease_until FROM public.",
            $table,
            "
                WHERE submission_id = $1 AND attempt = $2 AND result IS NULL FOR UPDATE
             ), renewed AS (
                UPDATE public.",
            $table,
            " AS task
                SET lease_until = GREATEST(locked.lease_until,
                    clock_timestamp() + $3::integer * INTERVAL '1 second')
                FROM locked
                WHERE task.submission_id = locked.submission_id
                  AND locked.lease_until > clock_timestamp()
                RETURNING task.submission_id
             )
             SELECT CASE WHEN $6::integer IS NOT NULL THEN (
                 SELECT payload FROM public.codenexus_v2_judge_cases
                 WHERE problem_id = $4 AND revision = $5 AND case_index = $6
             ) END FROM renewed"
        )
    };
}

const RENEW_PYTHON_SQL: &str = renew_task_sql!("codenexus_v2_tasks");
const RENEW_CPP_SQL: &str = renew_task_sql!("codenexus_v2_cpp_tasks");

const STATUS_SQL: &str = "SELECT submission.id, submission.problem_id, submission.revision,
        CASE WHEN COALESCE(contest.format = 'OI' AND NOT contest.unfrozen AND submission.contest_official, false)
                  AND task.result IS NOT NULL AND task.result <> '\"compilation_error\"'::jsonb
             THEN 'submitted'
             WHEN task.result IS NOT NULL THEN 'finished'
             WHEN task.lease_until > statement_timestamp() THEN 'running'
             ELSE 'queued' END,
        CASE WHEN COALESCE(contest.format = 'OI' AND NOT contest.unfrozen AND submission.contest_official, false)
                  AND task.result IS NOT NULL AND task.result <> '\"compilation_error\"'::jsonb
             THEN NULL::jsonb
             ELSE task.result END,
        CASE WHEN COALESCE(contest.format = 'OI' AND NOT contest.unfrozen AND submission.contest_official, false)
                  AND task.result IS NOT NULL AND task.result <> '\"compilation_error\"'::jsonb
             THEN NULL::smallint
             ELSE task.partial_score END
 FROM public.codenexus_v2_submissions AS submission
 LEFT JOIN public.codenexus_v2_contests AS contest ON contest.contest_id = submission.contest_id
 JOIN LATERAL (
     SELECT result, lease_until, partial_score FROM public.codenexus_v2_tasks
     WHERE submission.language = 'python3' AND submission_id = submission.id
     UNION ALL
     SELECT result, lease_until, partial_score FROM public.codenexus_v2_cpp_tasks
     WHERE submission.language <> 'python3' AND submission_id = submission.id
     LIMIT 1
 ) AS task ON true
 WHERE submission.id = $1 AND submission.learner_id = $2";

pub(crate) fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(trimmed);
    unbracketed
        .parse::<IpAddr>()
        .is_ok_and(|addr| addr.is_loopback())
}

/// Remove embedded userinfo passwords and libpq `password=...` tokens from a
/// PostgreSQL connection string or error message before logging or returning it.
pub fn redact_database_url(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let after_scheme = &rest[scheme_pos + 3..];
        let authority_end = after_scheme
            .find(['/', '?', '#', ' ', '\t', '\r', '\n'])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            output.push_str(&rest[..scheme_pos + 3]);
            output.push_str("[redacted]@");
            output.push_str(&authority[at_pos + 1..]);
            rest = &after_scheme[authority_end..];
        } else {
            output.push_str(&rest[..scheme_pos + 3 + authority_end]);
            rest = &after_scheme[authority_end..];
        }
    }
    output.push_str(rest);
    redact_kv_passwords(&output)
}

fn redact_kv_passwords(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("password") {
        let start = cursor + rel;
        let after_key = start + "password".len();
        let boundary_ok = start == 0
            || matches!(
                bytes[start - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b'?' | b'&' | b';' | b',' | b'('
            );
        let mut eq_pos = after_key;
        while eq_pos < bytes.len() && matches!(bytes[eq_pos], b' ' | b'\t') {
            eq_pos += 1;
        }
        if !boundary_ok || eq_pos >= bytes.len() || bytes[eq_pos] != b'=' {
            out.push_str(&input[cursor..after_key]);
            cursor = after_key;
            continue;
        }
        let mut val_start = eq_pos + 1;
        while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'\t') {
            val_start += 1;
        }
        out.push_str(&input[cursor..val_start]);
        out.push_str("[redacted]");
        let mut val_end = val_start;
        if val_end < bytes.len() && bytes[val_end] == b'\'' {
            val_end += 1;
            while val_end < bytes.len() {
                if bytes[val_end] == b'\\' {
                    val_end += 1;
                    if let Some(ch) = input[val_end..].chars().next() {
                        val_end += ch.len_utf8();
                    }
                    continue;
                }
                if bytes[val_end] == b'\'' {
                    val_end += 1;
                    break;
                }
                val_end += 1;
            }
        } else {
            while val_end < bytes.len()
                && !matches!(
                    bytes[val_end],
                    b' ' | b'\t' | b'\n' | b'\r' | b'&' | b';' | b')'
                )
            {
                val_end += 1;
            }
        }
        cursor = val_end;
    }
    out.push_str(&input[cursor..]);
    out
}

pub(super) fn parse_database_config(
    url: &str,
    default_connect_timeout: Duration,
    allow_insecure_remote: bool,
) -> Result<postgres::Config> {
    if url.trim().is_empty() || url.contains('\0') {
        return Err("invalid PostgreSQL connection configuration".into());
    }
    let mut config: postgres::Config = url
        .parse()
        .map_err(|_| "invalid PostgreSQL connection configuration")?;
    if !matches!(config.get_ssl_mode(), SslMode::Disable | SslMode::Prefer) {
        return Err(
            "PostgreSQL TLS (sslmode=require) is not supported by this NoTls build; route through a loopback TLS proxy/tunnel"
                .into(),
        );
    }
    let has_remote_tcp = config
        .get_hosts()
        .iter()
        .any(|host| matches!(host, Host::Tcp(name) if !is_loopback_host(name)));
    if has_remote_tcp && config.get_ssl_mode() != SslMode::Disable && !allow_insecure_remote {
        return Err(
            "refusing unencrypted NoTls connection to non-loopback PostgreSQL host; use a loopback TLS proxy/tunnel or set sslmode=disable / CODENEXUS_ALLOW_INSECURE_REMOTE_DB=1"
                .into(),
        );
    }
    if config.get_connect_timeout().is_none() {
        config.connect_timeout(default_connect_timeout);
    }
    config.keepalives(true);
    config.keepalives_idle(Duration::from_secs(30));
    Ok(config)
}

pub(super) fn connect_client(url: &str, default_connect_timeout: Duration) -> Result<Client> {
    let allow_insecure_remote = std::env::var("CODENEXUS_ALLOW_INSECURE_REMOTE_DB")
        .ok()
        .as_deref()
        == Some("1");
    let config = parse_database_config(url, default_connect_timeout, allow_insecure_remote)?;
    config
        .connect(NoTls)
        .map_err(|err| redact_database_url(&format!("database connection failed: {err}")).into())
}

/// Apply the same trigger policy to new, upgraded and restored logical databases.
pub fn secure_outbox_triggers(tx: &mut Transaction<'_>) -> Result<()> {
    tx.batch_execute(include_str!("store/outbox_trigger_access.sql"))?;
    Ok(())
}

pub fn connect_postgres(url: &str) -> Result<Client> {
    let mut client = connect_client(url, Duration::from_secs(10))?;
    client.batch_execute(
        "SET statement_timeout = '60s';
         SET idle_in_transaction_session_timeout = '60s';
         SET lock_timeout = '30s';",
    )?;
    Ok(client)
}

pub fn connect_postgres_for_reads(url: &str) -> Result<Client> {
    let mut client = connect_client(url, Duration::from_secs(5))?;
    client.batch_execute(
        "SET statement_timeout = '5s';
         SET idle_in_transaction_session_timeout = '30s';
         SET lock_timeout = '10s';",
    )?;
    Ok(client)
}

pub fn lock_account_writes_tx(tx: &mut postgres::Transaction<'_>, account_id: &str) -> Result<()> {
    lock_account_writes(tx, account_id)
}

impl super::service::SessionStore for Store {
    fn connect_for_reads(url: &str) -> Result<Self> {
        Store::connect_for_reads(url)
    }

    fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        Store::session_principal(self, token)
    }

    fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool> {
        Store::session_still_active(self, token, owner)
    }
}

impl Store {
    fn from_client(client: Client) -> Self {
        Self {
            client,
            standings: standings::StandingsCache::default(),
            statements: std::array::from_fn(|_| None),
        }
    }

    pub(super) fn prepare_cached(&mut self, key: StmtKey, sql: &'static str) -> Result<Statement> {
        let index = key as usize;
        if let Some(statement) = &self.statements[index] {
            return Ok(statement.clone());
        }
        let statement = self.client.prepare(sql)?;
        self.statements[index] = Some(statement.clone());
        Ok(statement)
    }

    pub fn connect(url: &str) -> Result<Self> {
        let mut client = connect_client(url, Duration::from_secs(10))?;
        client.batch_execute(
            "SET statement_timeout = '60s';
             SET idle_in_transaction_session_timeout = '60s';
             SET lock_timeout = '30s';",
        )?;
        Ok(Self::from_client(client))
    }

    pub fn init(&mut self) -> Result<()> {
        let mut transaction = self.client.transaction()?;
        // IF NOT EXISTS alone does not serialize concurrent DDL.
        transaction.query_one("SELECT pg_advisory_xact_lock(1129207346::bigint)", &[])?;
        migrations::apply(&mut transaction)?;
        transaction.commit()?;
        self.statements = std::array::from_fn(|_| None);
        self.standings = standings::StandingsCache::default();
        Ok(())
    }

    /// Initialize a dedicated `codenexus_core` logical database without creating
    /// Community, Learning, or Teaching owned base tables.
    pub fn init_core_only(&mut self) -> Result<()> {
        let mut transaction = self.client.transaction()?;
        transaction.query_one("SELECT pg_advisory_xact_lock(1129207346::bigint)", &[])?;
        migrations::apply_core_only(&mut transaction)?;
        transaction.commit()?;
        self.statements = std::array::from_fn(|_| None);
        self.standings = standings::StandingsCache::default();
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
        if problem.trim().is_empty()
            || revision.trim().is_empty()
            || problem.contains('\0')
            || revision.contains('\0')
        {
            return Err("problem and revision are required".into());
        }
        if cases.is_empty() {
            return Err("a revision must have at least one test case".into());
        }
        validate_judge_cases(cases)?;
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
            "INSERT INTO public.codenexus_v2_problem_versions (problem_id, revision, cases, time_limit_ms, memory_limit_mib, subtasks, time_policy)
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (problem_id, revision) DO NOTHING",
            &[&problem, &revision, &cases, &time_ms, &memory_mib, &subtasks, &limits.time_policy_name()],
        )?;
        if inserted == 0 {
            let identical: bool = transaction
                .query_one(
                    "SELECT cases = $3 AND time_limit_ms=$4 AND memory_limit_mib=$5 AND subtasks=$6 AND time_policy=$7 FROM public.codenexus_v2_problem_versions
                     WHERE problem_id = $1 AND revision = $2",
                    &[&problem, &revision, &cases, &time_ms, &memory_mib, &subtasks, &limits.time_policy_name()],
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

    /// Accepted languages for new submissions in this database.
    pub fn enabled_judge_languages(&mut self) -> Result<Vec<&'static str>> {
        let row = self.client.query_one(
            "SELECT cpp_enabled, c11_enabled, cpp20_enabled, java_enabled, rust_enabled, go_enabled, nodejs_enabled, pypy3_enabled
             FROM public.codenexus_v2_judge_languages WHERE singleton",
            &[],
        )?;
        let mut langs = vec!["python3"];
        if row.get::<_, bool>(0) {
            langs.push("cpp");
        }
        if row.get::<_, bool>(1) {
            langs.push("c11");
        }
        if row.get::<_, bool>(2) {
            langs.push("cpp20");
        }
        if row.get::<_, bool>(3) {
            langs.push("java");
        }
        if row.get::<_, bool>(4) {
            langs.push("rust");
        }
        if row.get::<_, bool>(5) {
            langs.push("go");
        }
        if row.get::<_, bool>(6) {
            langs.push("nodejs");
        }
        if row.get::<_, bool>(7) {
            langs.push("pypy3");
        }
        Ok(langs)
    }

    /// Deployment administration. Existing jobs remain available to their workers.
    pub fn set_cpp_enabled(&mut self, enabled: bool) -> Result<()> {
        self.set_language_enabled(Language::Cpp, enabled)
    }

    pub fn set_language_enabled(&mut self, language: Language, enabled: bool) -> Result<()> {
        let sql = match language {
            Language::Python3 => return Ok(()),
            Language::Cpp => {
                "UPDATE public.codenexus_v2_judge_languages SET cpp_enabled=$1 WHERE singleton"
            }
            Language::C11 => {
                "UPDATE public.codenexus_v2_judge_languages SET c11_enabled=$1 WHERE singleton"
            }
            Language::Cpp20 => {
                "UPDATE public.codenexus_v2_judge_languages SET cpp20_enabled=$1 WHERE singleton"
            }
            Language::Java => {
                "UPDATE public.codenexus_v2_judge_languages SET java_enabled=$1 WHERE singleton"
            }
            Language::Rust => {
                "UPDATE public.codenexus_v2_judge_languages SET rust_enabled=$1 WHERE singleton"
            }
            Language::Go => {
                "UPDATE public.codenexus_v2_judge_languages SET go_enabled=$1 WHERE singleton"
            }
            Language::NodeJs => {
                "UPDATE public.codenexus_v2_judge_languages SET nodejs_enabled=$1 WHERE singleton"
            }
            Language::PyPy3 => {
                "UPDATE public.codenexus_v2_judge_languages SET pypy3_enabled=$1 WHERE singleton"
            }
        };
        self.client.execute(sql, &[&enabled])?;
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
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12
             WHERE public.codenexus_v2_language_enabled($12)
             ON CONFLICT (id) DO NOTHING",
            params,
        )?;
        if inserted == 1 {
            let insert_task_sql = match language {
                Language::Python3 => INSERT_PYTHON_TASK_SQL,
                _ => INSERT_CPP_TASK_SQL,
            };
            transaction.execute(insert_task_sql, &[&submission.id()])?;
        } else {
            let existing = transaction.query_opt(
                "SELECT learner_id = $2 AND problem_id = $3 AND revision = $4
                            AND ($9::text IS NOT NULL OR received_at = $5) AND source = $6
                            AND class_id IS NOT DISTINCT FROM $7
                            AND assignment_id IS NOT DISTINCT FROM $8
                            AND contest_id IS NOT DISTINCT FROM $9 AND language = $10
                     FROM public.codenexus_v2_submissions
                     WHERE id = $1",
                &[&params[..9], &params[11..]].concat(),
            )?;
            match existing {
                None => return Err(crate::ide::IdeError::LanguageDisabled.into()),
                Some(row) if !row.get::<_, bool>(0) => {
                    return Err(enqueue_batch::SUBMISSION_CONFLICT.into());
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Subscribe before the first queue scan so a concurrent commit cannot be missed.
    pub fn listen_for_judge_tasks(&mut self) -> Result<()> {
        self.client
            .batch_execute("LISTEN codenexus_v2_judge_ready")?;
        Ok(())
    }

    /// Coalesce bursts. The queue and its expiring leases remain authoritative.
    pub fn wait_for_judge_tasks(&mut self, timeout: Duration) -> Result<bool> {
        use postgres::fallible_iterator::FallibleIterator;
        let mut notifications = self.client.notifications();
        let ready = notifications.timeout_iter(timeout).next()?.is_some();
        let buffered = notifications.len();
        notifications.iter().take(buffered).count()?;
        Ok(ready)
    }

    pub fn claim(&mut self, lease_secs: i32) -> Result<Option<Claim>> {
        self.claim_for(Language::Python3, lease_secs)
    }

    pub fn claim_for(&mut self, language: Language, lease_secs: i32) -> Result<Option<Claim>> {
        self.claim_matching(language, lease_secs, false)
    }

    pub fn claim_python_stdio(&mut self, lease_secs: i32) -> Result<Option<Claim>> {
        self.claim_stdio_for(Language::Python3, lease_secs)
    }

    /// Lease only ordinary standard-I/O jobs from the requested language queue.
    pub fn claim_stdio_for(
        &mut self,
        language: Language,
        lease_secs: i32,
    ) -> Result<Option<Claim>> {
        self.claim_matching(language, lease_secs, true)
    }

    fn claim_matching(
        &mut self,
        language: Language,
        lease_secs: i32,
        stdio_only: bool,
    ) -> Result<Option<Claim>> {
        if lease_secs <= 0 {
            return Err("lease duration must be positive".into());
        }
        let claim_stmt = match language {
            Language::Python3 if stdio_only => {
                self.prepare_cached(StmtKey::ClaimPythonStdio, CLAIM_PYTHON_STDIO_SQL)?
            }
            Language::Python3 => self.prepare_cached(StmtKey::ClaimPython, CLAIM_PYTHON_SQL)?,
            _ if stdio_only => self.prepare_cached(StmtKey::ClaimCppStdio, CLAIM_CPP_STDIO_SQL)?,
            _ => self.prepare_cached(StmtKey::ClaimCpp, CLAIM_CPP_SQL)?,
        };
        let detail_stmt = self.prepare_cached(StmtKey::ClaimDetail, CLAIM_DETAIL_SQL)?;
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        let row = match language {
            Language::Python3 if !stdio_only => {
                transaction.query_opt(&claim_stmt, &[&lease_secs])?
            }
            _ => transaction.query_opt(&claim_stmt, &[&lease_secs, &language_id(language)])?,
        };
        let claim = if let Some(task) = row {
            let submission_id: String = task.get(0);
            // Read the effective revision after locking the task, using a fresh snapshot.
            let row = transaction.query_one(&detail_stmt, &[&submission_id])?;
            // A concurrent rejudge can change the revision while the lease is acquired.
            if stdio_only
                && (row.get::<_, &str>("io_mode") != "stdio"
                    || row.get::<_, bool>("answer_only")
                    || row.get::<_, Option<&str>>("checker_source").is_some()
                    || row.get::<_, Option<&str>>("interactor_source").is_some())
            {
                transaction.rollback()?;
                return Ok(None);
            }
            let base_case_count = usize::try_from(row.get::<_, i32>("case_count"))?;
            let hack_case_count = usize::try_from(row.get::<_, i32>("hack_case_count"))?;
            let mut subtasks: Vec<super::Subtask> = serde_json::from_value(row.get("subtasks"))?;
            if hack_case_count > 0 {
                if let Some(last) = subtasks.last_mut() {
                    last.case_count = last
                        .case_count
                        .saturating_add(u16::try_from(hack_case_count).unwrap_or(u16::MAX));
                }
            }
            let claim = Claim {
                submission_id,
                attempt: task.get(1),
                language,
                source: String::from_utf8(row.get("source"))?,
                contest_id: row.get("contest_id"),
                problem_id: row.get("problem_id"),
                revision: row.get("revision"),
                case_count: base_case_count + hack_case_count,
                base_case_count,
                limits: limits_from_row(&row)?,
                subtasks,
                checker_source: row.get("checker_source"),
                interactor_source: row.get("interactor_source"),
                io_mode: super::IoMode::from_db(row.get::<_, &str>("io_mode")),
                io_filename: row.get("io_filename"),
                answer_only: row.get("answer_only"),
            };
            super::subtasks::validate_subtasks(&claim.subtasks, claim.case_count)?;
            Some(claim)
        } else {
            None
        };
        transaction.commit()?;
        Ok(claim)
    }

    pub fn claim_case(&mut self, claim: &Claim, index: usize) -> Result<TestCase> {
        if index >= claim.case_count {
            return Err("test case index is outside the claimed revision".into());
        }
        if index < claim.base_case_count {
            let stmt = self.prepare_cached(StmtKey::ClaimCase, CLAIM_CASE_SQL)?;
            let row = self.client.query_one(
                &stmt,
                &[&claim.problem_id, &claim.revision, &i32::try_from(index)?],
            )?;
            return Ok(serde_json::from_value(row.get(0))?);
        }
        let contest_id = claim
            .contest_id
            .as_deref()
            .ok_or("contest hack case requires contest scope")?;
        let hack_idx = i32::try_from(index - claim.base_case_count)?;
        let row = self.client.query_one(
            "SELECT payload FROM public.codenexus_v2_contest_hack_cases
             WHERE contest_id = $1 AND problem_id = $2 AND revision = $3 AND case_index = $4",
            &[&contest_id, &claim.problem_id, &claim.revision, &hack_idx],
        )?;
        Ok(serde_json::from_value(row.get(0))?)
    }

    pub fn finish(&mut self, claim: &Claim, result: RunResult) -> Result<bool> {
        self.finish_with_fault(claim, result, None, JudgeFault::Unspecified, None, None)
    }

    /// Worker entry point for a failed infrastructure step. The reason is safe
    /// for the operations console and cannot contain hidden inputs or secrets.
    pub fn finish_system_error(&mut self, claim: &Claim, reason: JudgeFault) -> Result<bool> {
        self.finish_with_fault(claim, RunResult::SystemError, None, reason, None, None)
    }

    /// Persist the worker's partial credit and verdict together under its lease.
    pub fn finish_scored(&mut self, claim: &Claim, result: RunResult, points: u16) -> Result<bool> {
        let partial = Self::partial_score(claim, result, Some(points))?;
        self.finish_with_fault(claim, result, partial, JudgeFault::Unspecified, None, None)
    }

    fn partial_score(claim: &Claim, result: RunResult, points: Option<u16>) -> Result<Option<i16>> {
        if score(result) == points {
            return Ok(None);
        }
        let points = points.ok_or("missing score for the submission verdict")?;
        if !(1..10_000).contains(&points)
            || !super::subtasks::reachable_partial_score(&claim.subtasks, points)
            || matches!(
                result,
                RunResult::Accepted | RunResult::SystemError | RunResult::CompilationError
            )
        {
            return Err("invalid score for the submission verdict".into());
        }
        Ok(Some(i16::try_from(points)?))
    }

    pub fn finish_judged(
        &mut self,
        claim: &Claim,
        details: &JudgeAttemptDetails,
        reason: JudgeFault,
        diagnostic: Option<&super::runner::CompilationDiagnostic>,
    ) -> Result<bool> {
        if details.attempt != claim.attempt
            || details.revision != claim.revision
            || details.cases.len() != claim.case_count
            || details.groups.len() != claim.subtasks.len().max(1)
        {
            return Err("judge details do not match the claimed attempt".into());
        }
        let partial = Self::partial_score(claim, details.verdict, details.score_basis_points)?;
        self.finish_with_fault(
            claim,
            details.verdict,
            partial,
            reason,
            diagnostic,
            Some(details),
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
            None,
        )
    }

    fn finish_with_fault(
        &mut self,
        claim: &Claim,
        verdict: RunResult,
        partial: Option<i16>,
        reason: JudgeFault,
        diagnostic: Option<&super::runner::CompilationDiagnostic>,
        details: Option<&JudgeAttemptDetails>,
    ) -> Result<bool> {
        let result = serde_json::to_value(verdict)?;
        let mut transaction = self.client.transaction()?;
        let (lock_sql, update_sql) = match claim.language {
            Language::Python3 => (FINISH_LOCK_PYTHON_SQL, FINISH_UPDATE_PYTHON_SQL),
            _ => (FINISH_LOCK_CPP_SQL, FINISH_UPDATE_CPP_SQL),
        };
        // Check the database clock after acquiring the lock, so waiting cannot extend a lease.
        let task = transaction.query_opt(lock_sql, &[&claim.submission_id])?;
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
            update_sql,
            &[&claim.submission_id, &claim.attempt, &result, &partial],
        )?;
        if updated != 1 {
            return Ok(false);
        }
        if let Some(message) = diagnostic.map(|d| d.preview()) {
            transaction.execute("INSERT INTO public.codenexus_v2_compile_diagnostics (submission_id,attempt,message,truncated) VALUES($1,$2,$3,$4)", &[&claim.submission_id,&claim.attempt,&message.text.as_bytes(),&message.truncated])?;
        }
        if verdict == RunResult::SystemError {
            operations::record_fault(
                &mut transaction,
                &claim.submission_id,
                claim.attempt,
                reason,
            )?;
        }
        if let Some(details) = details {
            transaction.execute(
                "INSERT INTO public.codenexus_v2_judge_details (submission_id,attempt,details)
                 VALUES($1,$2,$3)",
                &[
                    &claim.submission_id,
                    &claim.attempt,
                    &serde_json::to_value(details)?,
                ],
            )?;
        }
        outbox::record_judgment(&mut transaction, claim, verdict, partial)?;
        transaction.commit()?;
        Ok(true)
    }

    pub fn renew(&mut self, claim: &Claim, lease_secs: i32) -> Result<bool> {
        Ok(self.renew_task(claim, lease_secs, None)?.is_some())
    }

    /// Renew the current attempt and fetch one case from its pinned judge revision.
    /// A lost lease returns no case, so the worker can stop before executing it.
    pub fn renew_and_claim_case(
        &mut self,
        claim: &Claim,
        lease_secs: i32,
        index: usize,
    ) -> Result<Option<TestCase>> {
        if index >= claim.case_count {
            return Err("test case index is outside the claimed revision".into());
        }
        if index < claim.base_case_count {
            let Some(row) = self.renew_task(claim, lease_secs, Some(i32::try_from(index)?))? else {
                return Ok(None);
            };
            let payload = row
                .try_get::<_, Option<Value>>(0)?
                .ok_or("test case is missing from the claimed revision")?;
            return Ok(Some(serde_json::from_value(payload)?));
        }
        if self.renew_task(claim, lease_secs, None)?.is_none() {
            return Ok(None);
        }
        let contest_id = claim
            .contest_id
            .as_deref()
            .ok_or("contest hack case requires contest scope")?;
        let hack_idx = i32::try_from(index - claim.base_case_count)?;
        let row = self.client.query_opt(
            "SELECT payload FROM public.codenexus_v2_contest_hack_cases
             WHERE contest_id = $1 AND problem_id = $2 AND revision = $3 AND case_index = $4",
            &[&contest_id, &claim.problem_id, &claim.revision, &hack_idx],
        )?;
        let Some(row) = row else {
            return Err("contest hack case is missing from the claimed revision".into());
        };
        Ok(Some(serde_json::from_value(row.get(0))?))
    }

    fn renew_task(
        &mut self,
        claim: &Claim,
        lease_secs: i32,
        case_index: Option<i32>,
    ) -> Result<Option<postgres::Row>> {
        if lease_secs <= 0 {
            return Err("lease duration must be positive".into());
        }
        let stmt = match claim.language {
            Language::Python3 => self.prepare_cached(StmtKey::RenewPython, RENEW_PYTHON_SQL)?,
            _ => self.prepare_cached(StmtKey::RenewCpp, RENEW_CPP_SQL)?,
        };
        // The materialized lock query supplies the lease timestamp only after
        // acquiring the row lock, including when a lock holder never updates it.
        Ok(self.client.query_opt(
            &stmt,
            &[
                &claim.submission_id,
                &claim.attempt,
                &lease_secs,
                &claim.problem_id,
                &claim.revision,
                &case_index,
            ],
        )?)
    }

    pub fn status(&mut self, principal: &Principal, id: &str) -> Result<Option<Status>> {
        if id.is_empty() || id.contains('\0') {
            return Ok(None);
        }
        let stmt = self.prepare_cached(StmtKey::Status, STATUS_SQL)?;
        let row = self.client.query_opt(&stmt, &[&id, &principal.id()])?;
        let Some(row) = row else {
            return Ok(None);
        };
        let result = row
            .get::<_, Option<Value>>(4)
            .map(serde_json::from_value)
            .transpose()?;
        let score_basis_points = row
            .try_get::<_, Option<i16>>(5)?
            .map(u16::try_from)
            .transpose()?
            .or_else(|| result.and_then(score));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ide::PublicSample;
    use crate::progression::Difficulty;

    #[test]
    fn redacts_uri_and_kv_database_passwords() {
        assert_eq!(
            redact_database_url("postgres://admin:s3cr3t@127.0.0.1:5432/codenexus"),
            "postgres://[redacted]@127.0.0.1:5432/codenexus"
        );
        assert_eq!(
            redact_database_url(
                "connect failed for postgresql://user:p@ss:word@db.example.com/oj?sslmode=require"
            ),
            "connect failed for postgresql://[redacted]@db.example.com/oj?sslmode=require"
        );
        assert_eq!(
            redact_database_url("host=127.0.0.1 user=postgres password=topsecret dbname=oj"),
            "host=127.0.0.1 user=postgres password=[redacted] dbname=oj"
        );
        assert_eq!(
            redact_database_url("host=127.0.0.1 password='with \\'quotes\\' inside' dbname=oj"),
            "host=127.0.0.1 password=[redacted] dbname=oj"
        );
        assert_eq!(
            redact_database_url("host=127.0.0.1 PASSWORD = 'spaced \\'secret\\'' dbname=oj"),
            "host=127.0.0.1 PASSWORD = [redacted] dbname=oj"
        );
        assert_eq!(
            redact_database_url("host=127.0.0.1 password='unclosed\\é"),
            "host=127.0.0.1 password=[redacted]"
        );
        assert_eq!(
            redact_database_url("password authentication failed for user postgres"),
            "password authentication failed for user postgres"
        );
        assert_eq!(
            redact_database_url(
                "postgres://127.0.0.1:5432/codenexus?password=qsecret&sslmode=disable"
            ),
            "postgres://127.0.0.1:5432/codenexus?password=[redacted]&sslmode=disable"
        );
        assert_eq!(
            redact_database_url("postgres://127.0.0.1:5432/codenexus"),
            "postgres://127.0.0.1:5432/codenexus"
        );
    }

    #[test]
    fn enforces_loopback_and_tls_transport_policy() {
        let timeout = Duration::from_secs(5);
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("LOCALHOST"));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("127.0.1.5"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("db.internal"));
        assert!(!is_loopback_host("10.0.0.5"));

        // Loopback connects cleanly and gets a bounded default timeout.
        let cfg = parse_database_config("postgres://u:p@127.0.0.1:5432/oj", timeout, false)
            .expect("loopback URL should parse");
        assert_eq!(cfg.get_connect_timeout(), Some(&timeout));

        // sslmode=require must fail closed under NoTls.
        let err = parse_database_config(
            "postgres://u:supersecret@127.0.0.1:5432/oj?sslmode=require",
            timeout,
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("sslmode=require"));
        assert!(!err.contains("supersecret"));

        // Remote plaintext host without explicit opt-in fails closed.
        let err =
            parse_database_config("postgres://u:supersecret@10.0.0.42:5432/oj", timeout, false)
                .unwrap_err()
                .to_string();
        assert!(err.contains("non-loopback"));
        assert!(!err.contains("supersecret"));

        // Explicit sslmode=disable or allow_insecure_remote allows remote host.
        assert!(parse_database_config(
            "postgres://u:p@10.0.0.42:5432/oj?sslmode=disable",
            timeout,
            false
        )
        .is_ok());
        assert!(parse_database_config("postgres://u:p@10.0.0.42:5432/oj", timeout, true).is_ok());

        // Malformed URL never leaks credentials in its error.
        let err = parse_database_config("postgres://u:my_secret_pw@:badport", timeout, false)
            .unwrap_err()
            .to_string();
        assert!(!err.contains("my_secret_pw"));
    }

    #[test]
    fn escapes_sql_like_wildcards_literally() {
        assert_eq!(discovery::escape_like_literal(""), "");
        assert_eq!(discovery::escape_like_literal("plain"), "plain");
        assert_eq!(
            discovery::escape_like_literal("100%_a\\b"),
            "100\\%\\_a\\\\b"
        );
        assert_eq!(
            discovery::escape_like_literal("%%%___"),
            "\\%\\%\\%\\_\\_\\_"
        );
        assert_eq!(
            discovery::escape_like_literal("算法_100%\\测试"),
            "算法\\_100\\%\\\\测试"
        );
    }

    #[test]
    fn statement_cache_keys_fit_within_slot_table() {
        assert!((StmtKey::PersonalContestRatingHistory as usize) < StmtKey::COUNT);
        assert_eq!(
            StmtKey::PersonalContestRatingHistory as usize + 1,
            StmtKey::COUNT
        );
    }

    #[test]
    fn rejects_nul_bytes_in_problem_metadata_and_samples() {
        let valid_sample = PublicSample::new("s1".into(), "1 2\n".into(), "3\n".into()).unwrap();
        let bad_sample = PublicSample::new("s1".into(), "1\0 2".into(), "3\n".into()).unwrap();
        let ok_problem = PublicProblem {
            problem_id: "p1",
            revision: "v1",
            title: "A+B",
            statement: "Add two numbers",
            difficulty: Difficulty::Basic,
            tags: &["math"],
            samples: &[valid_sample],
        };
        assert!(catalog::validate_metadata_for_test(&ok_problem, false).is_ok());

        let bad_title = PublicProblem {
            title: "A+B\0",
            ..ok_problem
        };
        assert!(catalog::validate_metadata_for_test(&bad_title, false).is_err());

        let bad_sample_problem = PublicProblem {
            samples: &[bad_sample],
            ..ok_problem
        };
        assert!(catalog::validate_metadata_for_test(&bad_sample_problem, false).is_err());
    }
}
