use std::fmt::Write;

use postgres::IsolationLevel;

use super::{assignment_grades, AssignmentReport, Principal, Result, Role, Store};
use crate::classroom::{
    analyze, ClassroomAggregate, ClassroomAnalysis, ClassroomProblem, Counts, EnrollmentCounts,
    InsightProvider,
};
use crate::runtime::RunResult;

impl Store {
    /// `None` selects every assignment in this class that the teacher can read.
    /// Returns `None` when no assignment matches. Absent students keep a row,
    /// and empty score cells mean there is no graded attempt in that period.
    pub fn export_assignment_grades_csv(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: Option<&str>,
    ) -> Result<Option<String>> {
        let mut csv = String::from("class_id,assignment_id,problem_id,revision,deadline,learner_id,has_submission,has_pending,has_system_error,on_time_score_basis_points,late_score_basis_points\r\n");
        let matched =
            self.with_assignment_reports(principal, class_id, assignment_id, |report| {
                let mut prefix = String::new();
                for id in [
                    &report.class_id,
                    &report.assignment_id,
                    &report.problem_id,
                    &report.revision,
                ] {
                    push_csv_identifier(&mut prefix, id);
                }
                write!(prefix, "{},", report.deadline).expect("writing a String");
                for learner in report.learners {
                    csv.push_str(&prefix);
                    push_csv_identifier(&mut csv, &learner.learner_id);
                    write!(
                        csv,
                        "{},{},{},",
                        learner.has_submission, learner.has_pending, learner.has_system_error
                    )
                    .expect("writing a String");
                    if let Some(grade) = learner.on_time {
                        write!(csv, "{}", grade.score_basis_points).expect("writing a String");
                    }
                    csv.push(',');
                    if let Some(grade) = learner.late {
                        write!(csv, "{}", grade.score_basis_points).expect("writing a String");
                    }
                    csv.push_str("\r\n");
                }
            })?;
        Ok(matched.then_some(csv))
    }

    pub(super) fn with_assignment_reports(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: Option<&str>,
        mut visit: impl FnMut(AssignmentReport),
    ) -> Result<bool> {
        if principal.role() != Role::Teacher {
            return Ok(false);
        }
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let rows = tx.query(
            "SELECT assignment_id, problem_id, revision, deadline, students
            FROM public.codenexus_v2_assignments WHERE class_id=$1 AND $2=ANY(teachers)
            AND ($3::text IS NULL OR assignment_id=$3) ORDER BY assignment_id COLLATE \"C\"",
            &[&class_id, &principal.id(), &assignment_id],
        )?;
        let matched = !rows.is_empty();
        for row in rows {
            let assignment_id: &str = row.get("assignment_id");
            let deadline = row.get("deadline");
            let students: Vec<&str> = row.get("students");
            let learners =
                assignment_grades(&mut tx, class_id, assignment_id, deadline, &students)?;
            visit(AssignmentReport {
                class_id: class_id.to_owned(),
                assignment_id: assignment_id.to_owned(),
                problem_id: row.get("problem_id"),
                revision: row.get("revision"),
                deadline,
                learners,
            });
        }
        tx.commit()?;
        Ok(matched)
    }

    /// Tags come from the assigned revision. Only judged outcomes contribute
    /// to attempt/pass counts. All enrolled learners contribute to participation.
    pub fn assignment_aggregate(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<ClassroomAggregate>> {
        if principal.role() != Role::Teacher {
            return Ok(None);
        }
        let row = self.client.query_opt(
            include_str!("analysis.sql"),
            &[
                &class_id,
                &assignment_id,
                &principal.id(),
                &serde_json::to_value(RunResult::Accepted)?,
                &serde_json::to_value(RunResult::SystemError)?,
            ],
        )?;
        let Some(row) = row else {
            return Ok(None);
        };
        let enrolled: usize = row.get::<_, i32>("enrolled").try_into()?;
        let count = |column: &str| usize::try_from(row.get::<_, i64>(column));
        let submitted = count("submitted")?;
        let learners = count("graded_learners")?;
        let summary = ClassroomAggregate::for_assignment(
            ClassroomProblem {
                problem_id: row.get("problem_id"),
                tags: row.get("tags"),
            },
            Counts {
                problem_count: 1,
                attempt_count: count("graded_attempts")?,
                learner_count: learners,
                learner_problem_count: learners,
                passed_learner_problem_count: count("passed_learners")?,
            },
            EnrollmentCounts {
                enrolled,
                submitted,
                unsubmitted: enrolled
                    .checked_sub(submitted)
                    .ok_or("invalid enrolled learner count")?,
            },
        )?;
        Ok(Some(summary))
    }

    /// Synchronous convenience API for callers that own their Store.
    pub fn assignment_analysis(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
        provider: Option<&dyn InsightProvider>,
    ) -> Result<Option<ClassroomAnalysis>> {
        Ok(self
            .assignment_aggregate(principal, class_id, assignment_id)?
            .map(|aggregate| analyze(aggregate, provider)))
    }
}

// Quote every identifier and protect leading spreadsheet formula markers.
fn push_csv_identifier(csv: &mut String, id: &str) {
    csv.push('"');
    if id.trim_start().starts_with(['=', '+', '-', '@']) || id.starts_with(['\t', '\n', '\r']) {
        csv.push('\'');
    }
    for ch in id.chars() {
        if ch == '"' {
            csv.push('"');
        }
        csv.push(ch);
    }
    csv.push_str("\",");
}
