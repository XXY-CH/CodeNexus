use crate::classroom::{
    aggregate, AggregateError, ClassroomAggregate, ClassroomAttempt, ClassroomProblem,
};
use crate::identity::{Principal, Role};
use crate::judging::{Submission, SubmissionContext, Verdict};
use crate::roster::{ClassLabel, RosterScope, SchoolRosters};

#[derive(Debug, PartialEq, Eq)]
pub enum TeacherReportError {
    ClassNotAssigned,
    InvalidReport(AggregateError),
}

/// Check the authenticated teacher against the roster for the requested year.
/// The service must load the assignment and its problems for this scoped class.
pub fn teacher_classroom_report<'a>(
    rosters: &SchoolRosters,
    scope: &RosterScope,
    label: ClassLabel,
    teacher: &Principal,
    assignment_id: &str,
    problems: &[ClassroomProblem],
    submissions: impl IntoIterator<Item = &'a Submission>,
) -> Result<ClassroomAggregate, TeacherReportError> {
    if teacher.role() != Role::Teacher {
        return Err(TeacherReportError::ClassNotAssigned);
    }
    let snapshot = rosters
        .snapshot(scope)
        .ok_or(TeacherReportError::ClassNotAssigned)?;
    let class_id = snapshot
        .class_id(label)
        .filter(|_| {
            snapshot
                .teacher_classes(teacher.id())
                .any(|assigned| assigned == label)
        })
        .ok_or(TeacherReportError::ClassNotAssigned)?;
    classroom_report(&class_id, assignment_id, problems, submissions)
        .map_err(TeacherReportError::InvalidReport)
}

/// Summarize the current judged submissions for one authorized assignment.
/// The service supplies its full problem list and one current row per submission.
/// Queued and infrastructure-failed attempts provide no learner outcome.
pub fn classroom_report<'a>(
    class_id: &str,
    assignment_id: &str,
    problems: &[ClassroomProblem],
    submissions: impl IntoIterator<Item = &'a Submission>,
) -> Result<ClassroomAggregate, AggregateError> {
    let mut attempts = Vec::new();
    for submission in submissions {
        if !matches!(submission.context(),
            SubmissionContext::ClassAssignment { class_id: c, assignment_id: a }
            if c == class_id && a == assignment_id)
        {
            continue;
        }
        if let Some(result) = submission.result() {
            attempts.push(ClassroomAttempt {
                learner_id: submission.learner_id().to_owned(),
                problem_id: submission.problem_id().to_owned(),
                passed: result.verdict() == Verdict::Accepted,
            });
        }
    }
    aggregate(problems, &attempts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judging::{JudgeResult, Outcome, SystemFailure};
    use crate::roster::{ClassRoster, Grade};

    #[test]
    fn report_access_follows_the_teacher_mapping_for_each_school_year() {
        let before = RosterScope {
            school_id: "school".into(),
            academic_year: 2026,
            grade: Grade::G10,
        };
        let after = RosterScope {
            academic_year: 2027,
            grade: Grade::G11,
            ..before.clone()
        };
        let original = ClassLabel::Numeric(14);
        let elective = ClassLabel::Elective(1);
        let class = |label, teacher: &str| ClassRoster {
            label,
            students: vec!["learner".into()],
            teachers: vec![teacher.into()],
        };
        let mut rosters = SchoolRosters::default();
        rosters
            .initialize(before.clone(), vec![class(original, "old")])
            .unwrap();
        rosters
            .regroup(&before, vec![class(elective, "new")])
            .unwrap();
        use crate::identity::{hash_password, login, AccountRecord};
        let hash = hash_password("example-teacher-password").unwrap();
        let identity = |id, role| {
            login(
                &AccountRecord {
                    id,
                    role,
                    enabled: true,
                    password_hash: &hash,
                },
                "example-teacher-password",
            )
            .unwrap()
        };
        let old_teacher = identity("old", "teacher");
        let new_teacher = identity("new", "teacher");
        let student = identity("old", "student");
        let report = |scope, label, teacher| {
            teacher_classroom_report(&rosters, scope, label, teacher, "weekly", &[], [])
        };
        assert!(report(&before, original, &old_teacher).is_ok());
        assert!(report(&after, elective, &new_teacher).is_ok());
        assert_eq!(
            report(&before, original, &student),
            Err(TeacherReportError::ClassNotAssigned)
        );
        assert_eq!(
            report(&after, elective, &old_teacher),
            Err(TeacherReportError::ClassNotAssigned)
        );
        assert_eq!(
            report(&before, original, &new_teacher),
            Err(TeacherReportError::ClassNotAssigned)
        );
    }

    #[test]
    fn a_classroom_report_only_uses_judgments_from_its_own_assignment() {
        let context = |class: &str| SubmissionContext::ClassAssignment {
            class_id: class.into(),
            assignment_id: "week-1".into(),
        };
        let ac =
            Outcome::Judged(JudgeResult::new(Verdict::Accepted, JudgeResult::FULL_SCORE).unwrap());
        let cases = [
            (context("a"), ac),
            (context("b"), ac),
            (SubmissionContext::PublicPractice, ac),
            (
                context("a"),
                Outcome::SystemFailure(SystemFailure::Infrastructure),
            ),
        ];
        let submissions: Vec<_> = cases
            .into_iter()
            .enumerate()
            .map(|(i, (context, outcome))| {
                let mut s = Submission::new(i.to_string(), "learner", "p", context, 0);
                let lease = s.claim(0, 5).unwrap();
                s.finish(&lease, 1, outcome);
                s
            })
            .collect();
        let problems = [ClassroomProblem {
            problem_id: "p".into(),
            tags: vec!["graphs".into()],
        }];
        let report = classroom_report("a", "week-1", &problems, &submissions).unwrap();
        assert_eq!(report.counts.attempt_count, 1);
        assert_eq!(report.counts.passed_learner_problem_count, 1);
    }
}
