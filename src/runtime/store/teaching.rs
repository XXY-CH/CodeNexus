use postgres::IsolationLevel;
use serde::Serialize;
use serde_json::Value;

use super::{Result, RunResult, StmtKey, Store};
use crate::ide::FormalSubmission;
use crate::identity::{Principal, Role};
use crate::judging::SubmissionContext;
use crate::roster::{ClassLabel, RosterSnapshot};

mod reporting;

const MY_ASSIGNMENTS_STUDENT_SQL: &str =
    "SELECT class_id, assignment_id, problem_id, revision, deadline, target_tiers
 FROM public.codenexus_v2_assignments WHERE class_id = $1 AND $2 = ANY(students)
   AND homework_id IS NULL
   AND ($3::text IS NULL OR assignment_id COLLATE \"C\" > $3)
 ORDER BY assignment_id COLLATE \"C\" LIMIT $4";

const MY_ASSIGNMENTS_TEACHER_SQL: &str =
    "SELECT class_id, assignment_id, problem_id, revision, deadline, target_tiers
 FROM public.codenexus_v2_assignments WHERE class_id = $1 AND $2 = ANY(teachers)
   AND homework_id IS NULL
   AND ($3::text IS NULL OR assignment_id COLLATE \"C\" > $3)
 ORDER BY assignment_id COLLATE \"C\" LIMIT $4";

const ASSIGNMENT_DETAIL_STUDENT_SQL: &str =
    "SELECT class_id, assignment_id, problem_id, revision, deadline, target_tiers
 FROM public.codenexus_v2_assignments WHERE class_id = $1 AND assignment_id = $2
   AND $3 = ANY(students)";

const ASSIGNMENT_DETAIL_TEACHER_SQL: &str =
    "SELECT class_id, assignment_id, problem_id, revision, deadline, target_tiers
 FROM public.codenexus_v2_assignments WHERE class_id = $1 AND assignment_id = $2
   AND $3 = ANY(teachers)";

const ASSIGNMENT_SUBMISSION_HISTORY_SQL: &str =
    "SELECT s.id, s.received_at, s.problem_id, s.revision, s.language,
        'assignment'::text,
        CASE WHEN s.id IS NULL THEN NULL
             WHEN s.result IS NOT NULL THEN 'finished'
             WHEN s.lease_until > statement_timestamp() THEN 'running'
             ELSE 'queued' END,
        s.result, s.partial_score
 FROM public.codenexus_v2_assignments a
 LEFT JOIN LATERAL (
     SELECT sub.id, sub.received_at, sub.problem_id, sub.revision, sub.language,
            t.result, t.lease_until, t.partial_score
     FROM (
         SELECT id, received_at, problem_id, revision, language
         FROM public.codenexus_v2_submissions
         WHERE learner_id = $4 AND class_id = a.class_id AND assignment_id = a.assignment_id
           AND ($6::bigint IS NULL OR (received_at, id COLLATE \"C\") < ($6, $7::text))
         ORDER BY received_at DESC, id COLLATE \"C\" DESC
         LIMIT $5
     ) sub
     JOIN LATERAL (
         SELECT result, lease_until, partial_score FROM public.codenexus_v2_tasks
         WHERE sub.language = 'python3' AND submission_id = sub.id
         UNION ALL
         SELECT result, lease_until, partial_score FROM public.codenexus_v2_cpp_tasks
         WHERE sub.language <> 'python3' AND submission_id = sub.id
         LIMIT 1
     ) t ON true
     ORDER BY sub.received_at DESC, sub.id COLLATE \"C\" DESC
 ) s ON true
 WHERE a.class_id = $1 AND a.assignment_id = $2
   AND (($8 AND $3 = ANY(a.teachers)) OR (NOT $8 AND $3 = ANY(a.students)))
   AND $4 = ANY(a.students)
 ORDER BY s.received_at DESC, s.id COLLATE \"C\" DESC";

#[derive(Clone, Copy)]
pub struct AssignmentDefinition<'a> {
    pub assignment_id: &'a str,
    pub problem_id: &'a str,
    pub revision: &'a str,
    pub deadline: i64,
}

#[derive(Debug)]
pub enum AssignmentPublishError {
    ClassNotFound,
    ProblemNotFound,
    Invalid,
    Conflict,
}

impl std::fmt::Display for AssignmentPublishError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ClassNotFound => "class is unavailable for assignment publication",
            Self::ProblemNotFound => "problem revision is unavailable for publication",
            Self::Invalid => "assignment, problem and revision are required",
            Self::Conflict => "assignment already exists with different data",
        })
    }
}

impl std::error::Error for AssignmentPublishError {}

/// Assignment metadata, with the exact problem revision selected at publication.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct AssignmentDetail {
    pub class_id: String,
    pub assignment_id: String,
    pub problem_id: String,
    pub revision: String,
    pub deadline: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_tiers: Option<Vec<String>>,
}

impl AssignmentDetail {
    fn from_row(row: &postgres::Row) -> Self {
        Self {
            class_id: row.get(0),
            assignment_id: row.get(1),
            problem_id: row.get(2),
            revision: row.get(3),
            deadline: row.get(4),
            target_tiers: row.get(5),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct AssignmentPage {
    pub assignments: Vec<AssignmentDetail>,
    /// Pass as `after` to fetch the next page of the same class.
    pub next: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct AssignmentSubmissionSource {
    pub submission_id: String,
    pub learner_id: String,
    pub received_at: i64,
    pub language: String,
    pub source: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct AssignmentReport {
    pub class_id: String,
    pub assignment_id: String,
    pub problem_id: String,
    pub revision: String,
    pub deadline: i64,
    pub learners: Vec<LearnerAssignmentReport>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LearnerAssignmentReport {
    pub learner_id: String,
    pub has_submission: bool,
    pub has_pending: bool,
    pub has_system_error: bool,
    pub on_time: Option<AssignmentGrade>,
    pub late: Option<AssignmentGrade>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct AssignmentGrade {
    pub submission_id: String,
    pub received_at: i64,
    pub result: RunResult,
    pub score_basis_points: u16,
}

impl Store {
    /// Publish for a class in the trusted, published roster snapshot.
    pub fn publish_assignment(
        &mut self,
        principal: &Principal,
        snapshot: &RosterSnapshot,
        class: ClassLabel,
        assignment: AssignmentDefinition<'_>,
    ) -> Result<String> {
        self.publish_assignment_with_tiers(principal, snapshot, class, assignment, None)
    }

    /// Publish for a class with optional A5 tiered-instruction target tiers.
    pub fn publish_assignment_with_tiers(
        &mut self,
        principal: &Principal,
        snapshot: &RosterSnapshot,
        class: ClassLabel,
        assignment: AssignmentDefinition<'_>,
        target_tiers: Option<&[String]>,
    ) -> Result<String> {
        let members = snapshot.classes().get(&class);
        let Some(members) = members.filter(|members| {
            principal.role() == Role::Teacher && members.teachers.contains(principal.id())
        }) else {
            return Err(AssignmentPublishError::ClassNotFound.into());
        };
        let class_id = snapshot
            .class_id(class)
            .ok_or(AssignmentPublishError::ClassNotFound)?;
        if assignment.assignment_id.trim().is_empty()
            || assignment.assignment_id.contains('\0')
            || assignment.problem_id.trim().is_empty()
            || assignment.problem_id.contains('\0')
            || assignment.revision.trim().is_empty()
            || assignment.revision.contains('\0')
        {
            return Err(AssignmentPublishError::Invalid.into());
        }
        let normalized_tiers = super::teaching_workflow::normalize_target_tiers(target_tiers)
            .map_err(|_| AssignmentPublishError::Invalid)?;

        let teachers: Vec<&str> = members.teachers.iter().map(String::as_str).collect();
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        let all_students: Vec<String> = members.students.iter().cloned().collect();
        let filtered_students = super::teaching_workflow::filter_students_by_tiers(
            &mut transaction,
            &class_id,
            &all_students,
            normalized_tiers.as_deref(),
        )?;
        let students: Vec<&str> = filtered_students.iter().map(String::as_str).collect();
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &class_id,
            &assignment.assignment_id,
            &assignment.problem_id,
            &assignment.revision,
            &assignment.deadline,
            &students,
            &teachers,
            &normalized_tiers,
        ];
        let inserted = transaction.execute(
            "INSERT INTO public.codenexus_v2_assignments
                 (class_id, assignment_id, problem_id, revision, deadline, students, teachers, target_tiers)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (class_id, assignment_id) DO NOTHING",
            params,
        );
        let inserted = match inserted {
            Err(error)
                if error.code() == Some(&postgres::error::SqlState::FOREIGN_KEY_VIOLATION) =>
            {
                return Err(AssignmentPublishError::ProblemNotFound.into());
            }
            result => result?,
        };
        if inserted == 1 {
            if let Err(error) = super::catalog::authorize_problem_binding(
                &mut transaction,
                principal,
                assignment.problem_id,
                assignment.revision,
            ) {
                if error.is::<super::catalog::ProblemBindingUnavailable>() {
                    return Err(AssignmentPublishError::ProblemNotFound.into());
                }
                return Err(error);
            }
        } else {
            let identical: bool = transaction
                .query_one(
                    "SELECT problem_id = $3 AND revision = $4 AND deadline = $5
                            AND students = $6 AND teachers = $7
                            AND target_tiers IS NOT DISTINCT FROM $8 AND homework_id IS NULL
                     FROM public.codenexus_v2_assignments
                     WHERE class_id = $1 AND assignment_id = $2",
                    params,
                )?
                .get(0);
            if !identical {
                return Err(AssignmentPublishError::Conflict.into());
            }
        }
        transaction.commit()?;
        Ok(class_id)
    }

    pub fn enqueue_assignment(
        &mut self,
        principal: &Principal,
        formal: &FormalSubmission,
    ) -> Result<()> {
        let submission = formal.submission();
        let SubmissionContext::ClassAssignment {
            class_id,
            assignment_id,
        } = submission.context()
        else {
            return Err("class-assignment context required".into());
        };
        if principal.role() != Role::Student || principal.id() != submission.learner_id() {
            return Err("class-assignment submissions require an authenticated learner".into());
        }

        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        let authorized = transaction.query_opt(
            "SELECT 1 FROM public.codenexus_v2_assignments
             WHERE class_id = $1 AND assignment_id = $2 AND problem_id = $3
               AND revision = $4 AND $5 = ANY(students) AND homework_id IS NULL",
            &[
                class_id,
                assignment_id,
                &submission.problem_id(),
                &formal.problem_revision(),
                &principal.id(),
            ],
        )?;
        if authorized.is_none() {
            return Err("submission does not match an enrolled class assignment".into());
        }
        Self::enqueue_in_scope(
            &mut transaction,
            formal,
            Some(class_id),
            Some(assignment_id),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Discover assignments from the immutable class membership captured at publication.
    pub fn my_assignments(
        &mut self,
        principal: &Principal,
        class_id: &str,
        after: Option<&str>,
        limit: u16,
    ) -> Result<AssignmentPage> {
        if !(1..=100).contains(&limit) {
            return Err("assignment limit must be 1..100".into());
        }
        if after.is_some_and(|v| v.contains('\0')) {
            return Err("invalid assignment cursor".into());
        }
        if class_id.is_empty() || class_id.contains('\0') {
            return Ok(AssignmentPage {
                assignments: Vec::new(),
                next: None,
            });
        }
        let stmt = match principal.role() {
            Role::Teacher => {
                self.prepare_cached(StmtKey::MyAssignmentsTeacher, MY_ASSIGNMENTS_TEACHER_SQL)?
            }
            Role::Student => {
                self.prepare_cached(StmtKey::MyAssignmentsStudent, MY_ASSIGNMENTS_STUDENT_SQL)?
            }
        };
        let rows = self.client.query(
            &stmt,
            &[&class_id, &principal.id(), &after, &(i64::from(limit) + 1)],
        )?;
        let more = rows.len() > usize::from(limit);
        let assignments: Vec<_> = rows
            .iter()
            .take(usize::from(limit))
            .map(AssignmentDetail::from_row)
            .collect();
        let next = assignments
            .last()
            .filter(|_| more)
            .map(|a| a.assignment_id.clone());
        Ok(AssignmentPage { assignments, next })
    }

    pub fn assignment_detail(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<AssignmentDetail>> {
        if class_id.is_empty()
            || class_id.contains('\0')
            || assignment_id.is_empty()
            || assignment_id.contains('\0')
        {
            return Ok(None);
        }
        let stmt = match principal.role() {
            Role::Teacher => self.prepare_cached(
                StmtKey::AssignmentDetailTeacher,
                ASSIGNMENT_DETAIL_TEACHER_SQL,
            )?,
            Role::Student => self.prepare_cached(
                StmtKey::AssignmentDetailStudent,
                ASSIGNMENT_DETAIL_STUDENT_SQL,
            )?,
        };
        Ok(self
            .client
            .query_opt(&stmt, &[&class_id, &assignment_id, &principal.id()])?
            .as_ref()
            .map(AssignmentDetail::from_row))
    }

    /// Includes a member who has never submitted. A missing or inaccessible assignment returns `None`.
    pub fn my_assignment_grade(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<LearnerAssignmentReport>> {
        if principal.role() != Role::Student
            || class_id.is_empty()
            || class_id.contains('\0')
            || assignment_id.is_empty()
            || assignment_id.contains('\0')
        {
            return Ok(None);
        }
        let system_error = serde_json::to_value(RunResult::SystemError)?;
        let row = self.client.query_opt(
            "WITH target AS (
                 SELECT a.class_id, a.assignment_id,
                        GREATEST(a.deadline, COALESCE(ext.extended_deadline, a.deadline)) AS effective_deadline
                 FROM public.codenexus_v2_assignments a
                 LEFT JOIN public.codenexus_v2_assignment_extensions ext
                   ON ext.class_id = a.class_id AND ext.assignment_id = a.assignment_id AND ext.learner_id = $3
                 WHERE a.class_id = $1 AND a.assignment_id = $2 AND $3 = ANY(a.students)
             ), attempts AS (
                 SELECT submission.id, submission.received_at, task.result,
                        CASE WHEN task.result IS NULL OR task.result = '\"system_error\"'::jsonb THEN NULL
                             WHEN task.result = '\"accepted\"'::jsonb THEN 10000
                             ELSE coalesce(task.partial_score, 0) END AS score_basis_points,
                        submission.received_at <= target.effective_deadline AS on_time
                 FROM target
                 JOIN public.codenexus_v2_submissions AS submission
                   ON submission.class_id = target.class_id
                  AND submission.assignment_id = target.assignment_id
                  AND submission.learner_id = $3
                 JOIN LATERAL (
                     SELECT result, partial_score FROM public.codenexus_v2_tasks
                     WHERE submission.language = 'python3' AND submission_id = submission.id
                     UNION ALL
                     SELECT result, partial_score FROM public.codenexus_v2_cpp_tasks
                     WHERE submission.language <> 'python3' AND submission_id = submission.id
                     LIMIT 1
                 ) AS task ON true
             ), activity AS (
                 SELECT bool_or(result IS NULL) AS has_pending,
                        bool_or(result IS NOT DISTINCT FROM $4) AS has_system_error
                 FROM attempts HAVING count(*) > 0
             ), best AS (
                 SELECT DISTINCT ON (on_time)
                        on_time, id, received_at, result, score_basis_points
                 FROM attempts
                 WHERE result IS NOT NULL AND result <> $4
                 ORDER BY on_time, score_basis_points DESC, received_at, id COLLATE \"C\"
             ), appeal_override AS (
                 SELECT override_score_bp
                 FROM public.codenexus_v2_grade_appeals
                 WHERE class_id = $1 AND assignment_id = $2 AND learner_id = $3
                   AND status = 'approved' AND override_score_bp IS NOT NULL
                 ORDER BY resolved_at DESC NULLS LAST, id DESC
                 LIMIT 1
             )
             SELECT $3::text, activity.has_pending IS NOT NULL,
                    COALESCE(activity.has_pending, false),
                    COALESCE(activity.has_system_error, false),
                    on_time.id, on_time.received_at, on_time.result,
                    CASE WHEN on_time.id IS NOT NULL THEN COALESCE(ao.override_score_bp, on_time.score_basis_points) ELSE NULL END,
                    late.id, late.received_at, late.result,
                    CASE WHEN late.id IS NOT NULL AND on_time.id IS NULL THEN COALESCE(ao.override_score_bp, late.score_basis_points) ELSE late.score_basis_points END
             FROM target
             LEFT JOIN activity ON true
             LEFT JOIN best AS on_time ON on_time.on_time
             LEFT JOIN best AS late ON NOT late.on_time
             LEFT JOIN appeal_override AS ao ON true",
            &[&class_id, &assignment_id, &principal.id(), &system_error],
        )?;
        row.as_ref().map(decode_learner_report).transpose()
    }

    /// Discover every attempt for one enrolled learner, including those absent
    /// from the best-score report. A student can select only their own history.
    pub fn assignment_submission_history(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
        learner_id: &str,
        before: Option<&super::HistoryCursor>,
        limit: u16,
    ) -> Result<Option<super::HistoryPage>> {
        if !(1..=100).contains(&limit) {
            return Err("history limit must be 1..100".into());
        }
        if before.is_some_and(|c| c.submission_id.contains('\0')) {
            return Err("invalid history cursor".into());
        }
        if (principal.role() == Role::Student && principal.id() != learner_id)
            || class_id.is_empty()
            || class_id.contains('\0')
            || assignment_id.is_empty()
            || assignment_id.contains('\0')
            || learner_id.is_empty()
            || learner_id.contains('\0')
        {
            return Ok(None);
        }
        let count = i64::from(limit) + 1;
        let is_teacher = principal.role() == Role::Teacher;
        let before_at = before.map(|c| c.received_at);
        let before_id = before.map(|c| c.submission_id.as_str());
        let stmt = self.prepare_cached(
            StmtKey::AssignmentSubmissionHistory,
            ASSIGNMENT_SUBMISSION_HISTORY_SQL,
        )?;
        let rows = self.client.query(
            &stmt,
            &[
                &class_id,
                &assignment_id,
                &principal.id(),
                &learner_id,
                &count,
                &before_at,
                &before_id,
                &is_teacher,
            ],
        )?;
        if rows.is_empty() {
            return Ok(None);
        }
        if rows[0].get::<_, Option<&str>>(0).is_none() {
            return Ok(Some(super::HistoryPage {
                entries: Vec::new(),
                next: None,
            }));
        }
        super::history::decode_history_rows(rows, limit).map(Some)
    }

    /// Only teachers in this assignment's publication snapshot can read a submission's source.
    pub fn assignment_submission_source(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
        submission_id: &str,
    ) -> Result<Option<AssignmentSubmissionSource>> {
        if principal.role() != Role::Teacher
            || class_id.is_empty()
            || class_id.contains('\0')
            || assignment_id.is_empty()
            || assignment_id.contains('\0')
            || submission_id.is_empty()
            || submission_id.contains('\0')
        {
            return Ok(None);
        }
        let row = self.client.query_opt(
            "SELECT s.id, s.learner_id, s.received_at, s.language, s.source
            FROM public.codenexus_v2_assignments a
            JOIN public.codenexus_v2_submissions s USING (class_id, assignment_id)
            WHERE a.class_id = $1 AND a.assignment_id = $2 AND s.id = $3
              AND $4 = ANY(a.teachers) AND s.learner_id = ANY(a.students)",
            &[&class_id, &assignment_id, &submission_id, &principal.id()],
        )?;
        row.map(|row| {
            Ok(AssignmentSubmissionSource {
                submission_id: row.get(0),
                learner_id: row.get(1),
                received_at: row.get(2),
                language: row.get(3),
                source: String::from_utf8(row.get(4))?,
            })
        })
        .transpose()
    }

    /// Return the report to an assigned teacher from the published roster.
    /// A missing or inaccessible assignment returns `None`.
    pub fn assignment_report(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<AssignmentReport>> {
        let mut report = None;
        self.with_assignment_reports(principal, class_id, Some(assignment_id), |row| {
            report = Some(row);
        })?;
        Ok(report)
    }
}

pub(super) fn assignment_grades_batch(
    client: &mut impl postgres::GenericClient,
    class_id: &str,
    assignments: &[(&str, i64)],
    students: &[&str],
) -> Result<Vec<Vec<LearnerAssignmentReport>>> {
    if assignments.is_empty() {
        return Ok(Vec::new());
    }
    if students.is_empty() {
        return Ok((0..assignments.len()).map(|_| Vec::new()).collect());
    }
    let assignment_ids: Vec<&str> = assignments.iter().map(|(id, _)| *id).collect();
    let deadlines: Vec<i64> = assignments.iter().map(|(_, d)| *d).collect();
    let system_error = serde_json::to_value(RunResult::SystemError)?;
    let rows = client.query(
        "WITH target_assignments AS (
             SELECT assignment_id, deadline, ord AS assignment_order
             FROM unnest($2::text[], $3::bigint[]) WITH ORDINALITY AS a(assignment_id, deadline, ord)
         ), attempts AS (
             SELECT submission.assignment_id, submission.id, submission.learner_id,
                    submission.received_at, task.result,
                    CASE WHEN task.result IS NULL OR task.result = '\"system_error\"'::jsonb THEN NULL
                         WHEN task.result = '\"accepted\"'::jsonb THEN 10000
                         ELSE coalesce(task.partial_score, 0) END AS score_basis_points,
                    submission.received_at <= GREATEST(ta.deadline, ext.extended_deadline) AS on_time
             FROM target_assignments AS ta
             JOIN public.codenexus_v2_submissions AS submission
               ON submission.class_id = $1
              AND submission.assignment_id = ta.assignment_id
              AND submission.learner_id = ANY($5::text[])
             LEFT JOIN public.codenexus_v2_assignment_extensions ext
               ON ext.class_id = $1 AND ext.assignment_id = ta.assignment_id
              AND ext.learner_id = submission.learner_id
             JOIN LATERAL (
                 SELECT result, partial_score FROM public.codenexus_v2_tasks
                 WHERE submission.language = 'python3' AND submission_id = submission.id
                 UNION ALL
                 SELECT result, partial_score FROM public.codenexus_v2_cpp_tasks
                 WHERE submission.language <> 'python3' AND submission_id = submission.id
                 LIMIT 1
             ) AS task ON true
         ), activity AS (
             SELECT assignment_id, learner_id,
                    bool_or(result IS NULL) AS has_pending,
                    bool_or(result IS NOT DISTINCT FROM $4) AS has_system_error
             FROM attempts GROUP BY assignment_id, learner_id
         ), best AS (
             SELECT DISTINCT ON (assignment_id, learner_id, on_time)
                    assignment_id, learner_id, on_time, id, received_at, result, score_basis_points
             FROM attempts
             WHERE result IS NOT NULL AND result <> $4
             ORDER BY assignment_id, learner_id, on_time, score_basis_points DESC, received_at, id COLLATE \"C\"
         ), appeal_overrides AS (
             SELECT DISTINCT ON (assignment_id, learner_id)
                    assignment_id, learner_id, override_score_bp
             FROM public.codenexus_v2_grade_appeals
             WHERE class_id = $1 AND assignment_id = ANY($2) AND learner_id = ANY($5)
               AND status = 'approved' AND override_score_bp IS NOT NULL
             ORDER BY assignment_id, learner_id, resolved_at DESC NULLS LAST, id DESC
         )
         SELECT student.id, activity.learner_id IS NOT NULL,
                COALESCE(activity.has_pending, false),
                COALESCE(activity.has_system_error, false),
                on_time.id, on_time.received_at, on_time.result,
                CASE WHEN on_time.id IS NOT NULL THEN COALESCE(ao.override_score_bp, on_time.score_basis_points) END,
                late.id, late.received_at, late.result,
                CASE WHEN late.id IS NOT NULL AND on_time.id IS NULL THEN COALESCE(ao.override_score_bp, late.score_basis_points) ELSE late.score_basis_points END
         FROM target_assignments AS ta
         CROSS JOIN unnest($5::text[]) WITH ORDINALITY AS student(id, roster_order)
         LEFT JOIN activity
           ON activity.assignment_id = ta.assignment_id AND activity.learner_id = student.id
         LEFT JOIN best AS on_time
           ON on_time.assignment_id = ta.assignment_id AND on_time.learner_id = student.id AND on_time.on_time
         LEFT JOIN best AS late
           ON late.assignment_id = ta.assignment_id AND late.learner_id = student.id AND NOT late.on_time
         LEFT JOIN appeal_overrides ao
           ON ao.assignment_id = ta.assignment_id AND ao.learner_id = student.id
         ORDER BY ta.assignment_order, student.roster_order",
        &[&class_id, &assignment_ids, &deadlines, &system_error, &students],
    )?;
    let mut grouped = Vec::with_capacity(assignments.len());
    let mut iter = rows.iter();
    for _ in 0..assignments.len() {
        let mut group = Vec::with_capacity(students.len());
        for _ in 0..students.len() {
            let row = iter.next().ok_or("missing batched learner grade row")?;
            group.push(decode_learner_report(row)?);
        }
        grouped.push(group);
    }
    Ok(grouped)
}

pub(super) fn decode_learner_report_at(
    row: &postgres::Row,
    offset: usize,
) -> Result<LearnerAssignmentReport> {
    Ok(LearnerAssignmentReport {
        learner_id: row.get(offset),
        has_submission: row.get(offset + 1),
        has_pending: row.get(offset + 2),
        has_system_error: row.get(offset + 3),
        on_time: grade(row, offset + 4)?,
        late: grade(row, offset + 8)?,
    })
}

fn decode_learner_report(row: &postgres::Row) -> Result<LearnerAssignmentReport> {
    decode_learner_report_at(row, 0)
}

fn grade(row: &postgres::Row, column: usize) -> Result<Option<AssignmentGrade>> {
    let Some(result) = row.get::<_, Option<Value>>(column + 2) else {
        return Ok(None);
    };
    let result = serde_json::from_value(result)?;
    Ok(Some(AssignmentGrade {
        submission_id: row.get(column),
        received_at: row.get(column + 1),
        result,
        score_basis_points: u16::try_from(row.try_get::<_, i32>(column + 3)?)?,
    }))
}
