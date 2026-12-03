use postgres::IsolationLevel;
use serde::Serialize;
use serde_json::Value;

use super::{score, Result, RunResult, Store};
use crate::ide::{FormalSubmission, Language};
use crate::identity::{Principal, Role};
use crate::judging::SubmissionContext;
use crate::roster::{ClassLabel, RosterSnapshot};

pub struct AssignmentDefinition<'a> {
    pub assignment_id: &'a str,
    pub problem_id: &'a str,
    pub revision: &'a str,
    pub deadline: i64,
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
            return Err("assignment publication requires an assigned teacher".into());
        };
        let class_id = snapshot.class_id(class).ok_or("class does not exist")?;
        if assignment.assignment_id.trim().is_empty()
            || assignment.problem_id.trim().is_empty()
            || assignment.revision.trim().is_empty()
        {
            return Err("assignment, problem and revision are required".into());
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
        )?;
        if inserted == 0 {
            let identical: bool = transaction
                .query_one(
                    "SELECT problem_id = $3 AND revision = $4 AND deadline = $5
                            AND students = $6 AND teachers = $7
                     FROM public.codenexus_v2_assignments
                     WHERE class_id = $1 AND assignment_id = $2",
                    params,
                )?
                .get(0);
            if !identical {
                return Err("assignment already exists with different data".into());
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
        if principal.role() != Role::Student
            || principal.id() != submission.learner_id()
            || formal.language() != Language::Python3
        {
            return Err(
                "class-assignment submissions require an authenticated Python3 learner".into(),
            );
        }

        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        let authorized = transaction.query_opt(
            "SELECT 1 FROM public.codenexus_v2_assignments
             WHERE class_id = $1 AND assignment_id = $2 AND problem_id = $3
               AND revision = $4 AND $5 = ANY(students)",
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

    /// Return the report to an assigned teacher from the published roster.
    /// A missing or inaccessible assignment returns `None`.
    pub fn assignment_report(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<AssignmentReport>> {
        if principal.role() != Role::Teacher {
            return Ok(None);
        }
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .read_only(true)
            .start()?;
        let assignment = transaction.query_opt(
            "SELECT problem_id, revision, deadline, students
             FROM public.codenexus_v2_assignments
             WHERE class_id = $1 AND assignment_id = $2 AND $3 = ANY(teachers)",
            &[&class_id, &assignment_id, &principal.id()],
        )?;
        let Some(assignment) = assignment else {
            return Ok(None);
        };
        let deadline: i64 = assignment.get(2);
        let students: Vec<String> = assignment.get(3);
        let accepted = serde_json::to_value(RunResult::Accepted)?;
        let system_error = serde_json::to_value(RunResult::SystemError)?;
        let rows = transaction.query(
            "WITH attempts AS (
                 SELECT submission.id, submission.learner_id, submission.received_at,
                        task.result, submission.received_at <= $3 AS on_time
                 FROM public.codenexus_v2_submissions AS submission
                 JOIN public.codenexus_v2_tasks AS task ON task.submission_id = submission.id
                 WHERE submission.class_id = $1 AND submission.assignment_id = $2
             ), activity AS (
                 SELECT learner_id, bool_or(result IS NULL) AS has_pending,
                        bool_or(result IS NOT DISTINCT FROM $5) AS has_system_error
                 FROM attempts GROUP BY learner_id
             ), best AS (
                 SELECT DISTINCT ON (learner_id, on_time)
                        learner_id, on_time, id, received_at, result
                 FROM attempts
                 WHERE result IS NOT NULL AND result <> $5
                 ORDER BY learner_id, on_time, (result = $4) DESC, received_at, id COLLATE \"C\"
             )
             SELECT student.id, activity.learner_id IS NOT NULL,
                    COALESCE(activity.has_pending, false),
                    COALESCE(activity.has_system_error, false),
                    on_time.id, on_time.received_at, on_time.result,
                    late.id, late.received_at, late.result
             FROM unnest($6::text[]) WITH ORDINALITY AS student(id, roster_order)
             LEFT JOIN activity ON activity.learner_id = student.id
             LEFT JOIN best AS on_time ON on_time.learner_id = student.id AND on_time.on_time
             LEFT JOIN best AS late ON late.learner_id = student.id AND NOT late.on_time
             ORDER BY student.roster_order",
            &[
                &class_id,
                &assignment_id,
                &deadline,
                &accepted,
                &system_error,
                &students,
            ],
        )?;
        transaction.commit()?;

        let learners = rows
            .iter()
            .map(|row| {
                Ok(LearnerAssignmentReport {
                    learner_id: row.get(0),
                    has_submission: row.get(1),
                    has_pending: row.get(2),
                    has_system_error: row.get(3),
                    on_time: grade(row, 4)?,
                    late: grade(row, 7)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Some(AssignmentReport {
            class_id: class_id.to_owned(),
            assignment_id: assignment_id.to_owned(),
            problem_id: assignment.get(0),
            revision: assignment.get(1),
            deadline,
            learners,
        }))
    }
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
        score_basis_points: score(result).ok_or("invalid assignment grade")?,
    }))
}
