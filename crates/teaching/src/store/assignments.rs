use postgres::IsolationLevel;

use codenexus_core::{
    identity::{Principal, Role},
    roster::{ClassLabel, RosterSnapshot},
    runtime::{
        store::{
            catalog::ProblemBindingUnavailable, AssignmentDefinition, AssignmentPublishError,
            AssignmentReport,
        },
        Result,
    },
};

use super::{
    authorize_teaching_problem_bindings, filter_students_by_tiers, normalize_target_tiers,
    TeachingStore,
};

impl TeachingStore {
    pub fn publish_assignment(
        &mut self,
        principal: &Principal,
        snapshot: &RosterSnapshot,
        class: ClassLabel,
        assignment: AssignmentDefinition<'_>,
    ) -> Result<String> {
        self.publish_assignment_with_tiers(principal, snapshot, class, assignment, None)
    }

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
        let normalized_tiers =
            normalize_target_tiers(target_tiers).map_err(|_| AssignmentPublishError::Invalid)?;

        let teachers: Vec<&str> = members.teachers.iter().map(String::as_str).collect();
        let mut transaction = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        let all_students: Vec<String> = members.students.iter().cloned().collect();
        let filtered_students = filter_students_by_tiers(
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
            if let Err(error) = authorize_teaching_problem_bindings(
                &mut transaction,
                principal,
                &[(assignment.problem_id, assignment.revision)],
            ) {
                if error.is::<ProblemBindingUnavailable>() {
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
