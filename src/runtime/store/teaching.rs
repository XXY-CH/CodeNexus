use postgres::IsolationLevel;
use serde::Serialize;
use serde_json::Value;

use super::{Result, RunResult, Store};
use crate::ide::FormalSubmission;
use crate::identity::{Principal, Role};
use crate::judging::SubmissionContext;
use crate::roster::{ClassLabel, RosterSnapshot};

mod reporting;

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
}

impl AssignmentDetail {
    fn from_row(row: &postgres::Row) -> Self {
        Self {
            class_id: row.get(0),
            assignment_id: row.get(1),
            problem_id: row.get(2),
            revision: row.get(3),
            deadline: row.get(4),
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
            || assignment.problem_id.trim().is_empty()
            || assignment.revision.trim().is_empty()
        {
            return Err(AssignmentPublishError::Invalid.into());
        }

        let students: Vec<&str> = members.students.iter().map(String::as_str).collect();
        let teachers: Vec<&str> = members.teachers.iter().map(String::as_str).collect();
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &class_id,
            &assignment.assignment_id,
            &assignment.problem_id,
            &assignment.revision,
            &assignment.deadline,
            &students,
            &teachers,
        ];
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        let inserted = transaction.execute(
            "INSERT INTO public.codenexus_v2_assignments
                 (class_id, assignment_id, problem_id, revision, deadline, students, teachers)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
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
                            AND students = $6 AND teachers = $7 AND homework_id IS NULL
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
        let sql = format!(
            "SELECT class_id, assignment_id, problem_id, revision, deadline
            FROM public.codenexus_v2_assignments WHERE class_id = $1 AND $2 = ANY({})
              AND homework_id IS NULL
              AND ($3::text IS NULL OR assignment_id COLLATE \"C\" > $3)
            ORDER BY assignment_id COLLATE \"C\" LIMIT $4",
            member_column(principal)
        );
        let rows = self.client.query(
            &sql,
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
        let sql = format!(
            "SELECT class_id, assignment_id, problem_id, revision, deadline
            FROM public.codenexus_v2_assignments WHERE class_id = $1 AND assignment_id = $2
              AND $3 = ANY({})",
            member_column(principal)
        );
        Ok(self
            .client
            .query_opt(&sql, &[&class_id, &assignment_id, &principal.id()])?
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
        if principal.role() != Role::Student {
            return Ok(None);
        }
        let Some(assignment) = self.assignment_detail(principal, class_id, assignment_id)? else {
            return Ok(None);
        };
        let students = [principal.id()];
        let mut grades = assignment_grades(
            &mut self.client,
            class_id,
            assignment_id,
            assignment.deadline,
            &students,
        )?;
        Ok(grades.pop())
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
        if principal.role() == Role::Student && principal.id() != learner_id {
            return Ok(None);
        }
        let sql = format!(
            "SELECT 1 FROM public.codenexus_v2_assignments WHERE class_id=$1
            AND assignment_id=$2 AND $3=ANY({}) AND $4=ANY(students)",
            member_column(principal)
        );
        if self
            .client
            .query_opt(
                &sql,
                &[&class_id, &assignment_id, &principal.id(), &learner_id],
            )?
            .is_none()
        {
            return Ok(None);
        }
        self.learner_history(learner_id, Some((class_id, assignment_id)), before, limit)
            .map(Some)
    }

    /// Only teachers in this assignment's publication snapshot can read a submission's source.
    pub fn assignment_submission_source(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
        submission_id: &str,
    ) -> Result<Option<AssignmentSubmissionSource>> {
        if principal.role() != Role::Teacher {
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

fn member_column(principal: &Principal) -> &'static str {
    match principal.role() {
        Role::Teacher => "teachers",
        Role::Student => "students",
    }
}

pub(super) fn assignment_grades(
    client: &mut impl postgres::GenericClient,
    class_id: &str,
    assignment_id: &str,
    deadline: i64,
    students: &[&str],
) -> Result<Vec<LearnerAssignmentReport>> {
    let system_error = serde_json::to_value(RunResult::SystemError)?;
    let rows = client.query(
        "WITH attempts AS (
                 SELECT submission.id, submission.learner_id, submission.received_at,
                        task.result, task.score_basis_points, submission.received_at <= $3 AS on_time
                 FROM public.codenexus_v2_submissions AS submission
                 JOIN public.codenexus_v2_all_tasks AS task ON task.submission_id = submission.id
                 WHERE submission.class_id = $1 AND submission.assignment_id = $2
                       AND submission.learner_id = ANY($5::text[])
             ), activity AS (
                 SELECT learner_id, bool_or(result IS NULL) AS has_pending,
                        bool_or(result IS NOT DISTINCT FROM $4) AS has_system_error
                 FROM attempts GROUP BY learner_id
             ), best AS (
                 SELECT DISTINCT ON (learner_id, on_time)
                        learner_id, on_time, id, received_at, result, score_basis_points
                 FROM attempts
                 WHERE result IS NOT NULL AND result <> $4
                 ORDER BY learner_id, on_time, score_basis_points DESC, received_at, id COLLATE \"C\"
             )
             SELECT student.id, activity.learner_id IS NOT NULL,
                    COALESCE(activity.has_pending, false),
                    COALESCE(activity.has_system_error, false),
                    on_time.id, on_time.received_at, on_time.result, on_time.score_basis_points,
                    late.id, late.received_at, late.result, late.score_basis_points
             FROM unnest($5::text[]) WITH ORDINALITY AS student(id, roster_order)
             LEFT JOIN activity ON activity.learner_id = student.id
             LEFT JOIN best AS on_time ON on_time.learner_id = student.id AND on_time.on_time
             LEFT JOIN best AS late ON late.learner_id = student.id AND NOT late.on_time
             ORDER BY student.roster_order",
        &[
            &class_id,
            &assignment_id,
            &deadline,
            &system_error,
            &students,
        ],
    )?;
    rows.iter()
        .map(|row| {
            Ok(LearnerAssignmentReport {
                learner_id: row.get(0),
                has_submission: row.get(1),
                has_pending: row.get(2),
                has_system_error: row.get(3),
                on_time: grade(row, 4)?,
                late: grade(row, 8)?,
            })
        })
        .collect()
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
