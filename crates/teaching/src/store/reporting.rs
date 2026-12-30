use std::fmt::Write;

use codenexus_core::{
    classroom::{analyze, ClassroomAggregate, ClassroomAnalysis, InsightProvider},
    identity::{Principal, Role},
    runtime::{
        store::{decode_learner_report_at, AssignmentReport, LearnerAssignmentReport},
        Result, RunResult,
    },
};

use super::TeachingStore;

impl TeachingStore {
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

    pub(crate) fn with_assignment_reports(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: Option<&str>,
        mut visit: impl FnMut(AssignmentReport),
    ) -> Result<bool> {
        if principal.role() != Role::Teacher
            || class_id.is_empty()
            || class_id.contains('\0')
            || assignment_id.is_some_and(|id| id.contains('\0'))
        {
            return Ok(false);
        }
        let system_error = serde_json::to_value(RunResult::SystemError)?;
        let rows = self.client.query(
            "WITH target_assignments AS (
                 SELECT assignment_id, problem_id, revision, deadline, students,
                        row_number() OVER (ORDER BY assignment_id COLLATE \"C\") AS assignment_order
                 FROM public.codenexus_v2_assignments
                 WHERE class_id = $1 AND $2 = ANY(teachers)
                   AND ($3::text IS NULL OR assignment_id = $3)
             ), enrolled AS (
                 SELECT ta.assignment_order, ta.assignment_id, ta.problem_id, ta.revision, ta.deadline,
                        student.id AS learner_id, student.roster_order
                 FROM target_assignments AS ta
                 LEFT JOIN LATERAL unnest(ta.students) WITH ORDINALITY AS student(id, roster_order) ON true
             ), attempts AS (
                 SELECT submission.assignment_id, submission.id, submission.learner_id,
                        submission.received_at, submission.result,
                        CASE WHEN submission.result IS NULL OR submission.result = '\"system_error\"'::jsonb THEN NULL
                             WHEN submission.result = '\"accepted\"'::jsonb THEN 10000
                             ELSE coalesce(submission.partial_score, 0) END AS score_basis_points,
                        submission.received_at <= GREATEST(ta.deadline, COALESCE(ext.extended_deadline, ta.deadline)) AS on_time
                 FROM target_assignments AS ta
                 JOIN public.codenexus_v2_teaching_proj_submissions AS submission
                   ON submission.class_id = $1
                  AND submission.assignment_id = ta.assignment_id
                  AND submission.learner_id = ANY(ta.students)
                 LEFT JOIN public.codenexus_v2_assignment_extensions AS ext
                   ON ext.class_id = $1
                  AND ext.assignment_id = ta.assignment_id
                  AND ext.learner_id = submission.learner_id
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
                 WHERE class_id = $1
                   AND ($3::text IS NULL OR assignment_id = $3)
                   AND status = 'approved' AND override_score_bp IS NOT NULL
                 ORDER BY assignment_id, learner_id, resolved_at DESC NULLS LAST, id DESC
             )
             SELECT e.assignment_id, e.problem_id, e.revision, e.deadline,
                    e.learner_id, activity.learner_id IS NOT NULL,
                    COALESCE(activity.has_pending, false),
                    COALESCE(activity.has_system_error, false),
                    on_time.id, on_time.received_at, on_time.result,
                    CASE WHEN on_time.id IS NOT NULL THEN COALESCE(ao.override_score_bp, on_time.score_basis_points) ELSE NULL END,
                    late.id, late.received_at, late.result,
                    CASE WHEN late.id IS NOT NULL AND on_time.id IS NULL THEN COALESCE(ao.override_score_bp, late.score_basis_points) ELSE late.score_basis_points END
             FROM enrolled AS e
             LEFT JOIN activity
               ON activity.assignment_id = e.assignment_id AND activity.learner_id = e.learner_id
             LEFT JOIN best AS on_time
               ON on_time.assignment_id = e.assignment_id AND on_time.learner_id = e.learner_id AND on_time.on_time
             LEFT JOIN best AS late
               ON late.assignment_id = e.assignment_id AND late.learner_id = e.learner_id AND NOT late.on_time
             LEFT JOIN appeal_overrides AS ao
               ON ao.assignment_id = e.assignment_id AND ao.learner_id = e.learner_id
             ORDER BY e.assignment_order, e.roster_order",
            &[&class_id, &principal.id(), &assignment_id, &system_error],
        )?;
        if rows.is_empty() {
            return Ok(false);
        }
        let mut current: Option<AssignmentReport> = None;
        for row in &rows {
            let row_assignment_id: &str = row.get(0);
            if current
                .as_ref()
                .is_some_and(|report| report.assignment_id != row_assignment_id)
            {
                if let Some(report) = current.take() {
                    visit(report);
                }
            }
            let report = current.get_or_insert_with(|| AssignmentReport {
                class_id: class_id.to_owned(),
                assignment_id: row_assignment_id.to_owned(),
                problem_id: row.get(1),
                revision: row.get(2),
                deadline: row.get(3),
                learners: Vec::new(),
            });
            if row.get::<_, Option<&str>>(4).is_some() {
                report.learners.push(decode_learner_report_at(row, 4)?);
            }
        }
        if let Some(report) = current {
            visit(report);
        }
        Ok(true)
    }

    pub fn assignment_aggregate(
        &mut self,
        principal: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<Option<ClassroomAggregate>> {
        if principal.role() != Role::Teacher
            || class_id.is_empty()
            || class_id.contains('\0')
            || assignment_id.is_empty()
            || assignment_id.contains('\0')
        {
            return Ok(None);
        }
        let row = self.client.query_opt(
            "SELECT a.problem_id, ARRAY[]::text[] AS tags,
                    cardinality(a.students) AS enrolled, activity.*
             FROM public.codenexus_v2_assignments a
             CROSS JOIN LATERAL (
                 SELECT count(DISTINCT s.learner_id) AS submitted,
                        count(*) FILTER (WHERE s.result IS NOT NULL AND s.result <> $5) AS graded_attempts,
                        count(DISTINCT s.learner_id) FILTER (WHERE s.result IS NOT NULL AND s.result <> $5) AS graded_learners,
                        count(DISTINCT s.learner_id) FILTER (WHERE s.result = $4) AS passed_learners
                 FROM public.codenexus_v2_teaching_proj_submissions s
                 WHERE s.class_id = a.class_id AND s.assignment_id = a.assignment_id
                   AND s.learner_id = ANY(a.students)
             ) activity
             WHERE a.class_id = $1 AND a.assignment_id = $2 AND $3 = ANY(a.teachers)",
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
        Ok(Some(ClassroomAggregate::for_assignment(
            codenexus_core::classroom::ClassroomProblem {
                problem_id: row.get("problem_id"),
                tags: row.get("tags"),
            },
            codenexus_core::classroom::Counts {
                problem_count: 1,
                attempt_count: count("graded_attempts")?,
                learner_count: learners,
                learner_problem_count: learners,
                passed_learner_problem_count: count("passed_learners")?,
            },
            codenexus_core::classroom::EnrollmentCounts {
                enrolled,
                submitted,
                unsubmitted: enrolled
                    .checked_sub(submitted)
                    .ok_or("invalid enrolled learner count")?,
            },
        )?))
    }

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

pub(crate) fn teaching_assignment_grades_batch(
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
                    submission.received_at, submission.result,
                    CASE WHEN submission.result IS NULL OR submission.result = '\"system_error\"'::jsonb THEN NULL
                         WHEN submission.result = '\"accepted\"'::jsonb THEN 10000
                         ELSE coalesce(submission.partial_score, 0) END AS score_basis_points,
                    submission.received_at <= GREATEST(ta.deadline, ext.extended_deadline) AS on_time
             FROM target_assignments AS ta
             JOIN public.codenexus_v2_teaching_proj_submissions AS submission
               ON submission.class_id = $1
              AND submission.assignment_id = ta.assignment_id
              AND submission.learner_id = ANY($5::text[])
             LEFT JOIN public.codenexus_v2_assignment_extensions ext
               ON ext.class_id = $1 AND ext.assignment_id = ta.assignment_id
              AND ext.learner_id = submission.learner_id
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
            group.push(decode_learner_report_at(row, 0)?);
        }
        grouped.push(group);
    }
    Ok(grouped)
}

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
