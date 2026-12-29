use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use postgres::{GenericClient, IsolationLevel, Row};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

use super::{
    AssignmentPublishError as Error, AssignmentReport, LearnerAssignmentReport, MyClass, Result,
    Store,
};
use crate::identity::{Principal, Role};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HomeworkDefinition {
    pub title: String,
    pub deadline: i64,
    pub allow_late: bool,
    pub problems: Vec<HomeworkProblem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_tiers: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HomeworkProblem {
    pub problem_id: String,
    pub revision: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Homework {
    pub class_id: String,
    pub homework_id: String,
    pub definition: HomeworkDefinition,
    pub published: bool,
    pub questions: Vec<HomeworkQuestion>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct HomeworkQuestion {
    pub position: u16,
    pub assignment_id: String,
}

const READ_HOMEWORK: &str = "
    SELECT h.homework_id, h.definition, h.students,
           ARRAY(SELECT a.assignment_id FROM public.codenexus_v2_assignments a
                 WHERE a.class_id = h.class_id AND a.homework_id = h.homework_id
                 ORDER BY a.homework_position)
    FROM public.codenexus_v2_homework h
    WHERE h.class_id = $1 AND ($3::text IS NULL OR h.homework_id = $3)
      AND CASE WHEN $4::boolean THEN
           (h.students IS NULL AND h.creator_id = $2) OR $2 = ANY(h.teachers)
          ELSE $2 = ANY(h.students) END
    ORDER BY h.homework_id COLLATE \"C\"";

fn decode(class_id: &str, row: Row) -> Result<(Homework, Option<Vec<String>>)> {
    let students: Option<Vec<String>> = row.get(2);
    let question_ids: Vec<String> = row.get(3);
    let homework = Homework {
        class_id: class_id.into(),
        homework_id: row.get(0),
        definition: serde_json::from_value(row.get(1))?,
        published: students.is_some(),
        questions: question_ids
            .into_iter()
            .zip(1..)
            .map(|(assignment_id, position)| HomeworkQuestion {
                position,
                assignment_id,
            })
            .collect(),
    };
    Ok((homework, students))
}

fn load(
    client: &mut impl GenericClient,
    actor: &Principal,
    class_id: &str,
    homework_id: &str,
) -> Result<Option<(Homework, Option<Vec<String>>)>> {
    client
        .query_opt(
            READ_HOMEWORK,
            &[
                &class_id,
                &actor.id(),
                &homework_id,
                &(actor.role() == Role::Teacher),
            ],
        )?
        .map(|row| decode(class_id, row))
        .transpose()
}

fn valid_text(value: &str, max_bytes: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max_bytes && !value.contains('\0')
}

fn valid_definition(definition: &HomeworkDefinition) -> bool {
    let mut ids = BTreeSet::new();
    let tiers_ok =
        super::teaching_workflow::normalize_target_tiers(definition.target_tiers.as_deref())
            .is_ok();
    tiers_ok
        && valid_text(&definition.title, 256)
        && definition.problems.len() <= 100
        && definition.problems.iter().all(|problem| {
            valid_text(&problem.problem_id, 256)
                && valid_text(&problem.revision, 256)
                && ids.insert(&problem.problem_id)
        })
}

impl Store {
    fn homework_class(&mut self, actor: &Principal, class_id: &str) -> Result<MyClass> {
        if actor.role() != Role::Teacher {
            return Err(Error::ClassNotFound.into());
        }
        self.my_classes(actor, None)?
            .into_iter()
            .find(|class| class.class_id == class_id)
            .ok_or_else(|| Error::ClassNotFound.into())
    }

    pub fn save_homework_draft(
        &mut self,
        actor: &Principal,
        class_id: &str,
        homework_id: &str,
        definition: &HomeworkDefinition,
    ) -> Result<Homework> {
        let class = self.homework_class(actor, class_id)?;
        if !valid_text(homework_id, 128) || !valid_definition(definition) {
            return Err(Error::Invalid.into());
        }
        let mut tx = self.client.transaction()?;
        Self::roster_class(&mut tx, actor, &class)?;
        let changed = tx.execute(
            "INSERT INTO public.codenexus_v2_homework AS h
                 (class_id, homework_id, creator_id, definition)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (class_id, homework_id) DO UPDATE SET definition = EXCLUDED.definition
             WHERE h.creator_id = EXCLUDED.creator_id AND h.students IS NULL",
            &[
                &class_id,
                &homework_id,
                &actor.id(),
                &serde_json::to_value(definition)?,
            ],
        )?;
        if changed == 0 {
            return Err(if load(&mut tx, actor, class_id, homework_id)?.is_some() {
                Error::Conflict
            } else {
                Error::ClassNotFound
            }
            .into());
        }
        tx.commit()?;
        Ok(Homework {
            class_id: class_id.into(),
            homework_id: homework_id.into(),
            definition: definition.clone(),
            published: false,
            questions: Vec::new(),
        })
    }

    pub fn publish_homework(
        &mut self,
        actor: &Principal,
        class_id: &str,
        homework_id: &str,
    ) -> Result<Homework> {
        let class = self.homework_class(actor, class_id)?;
        if !valid_text(homework_id, 128) {
            return Err(Error::Invalid.into());
        }
        let mut tx = self.client.transaction()?;
        let mut members = Self::roster_class(&mut tx, actor, &class)?;
        let row = tx
            .query_opt(
                "SELECT definition, students IS NOT NULL
                 FROM public.codenexus_v2_homework
                 WHERE class_id = $1 AND homework_id = $2 AND creator_id = $3
                 FOR UPDATE",
                &[&class_id, &homework_id, &actor.id()],
            )?
            .ok_or(Error::ClassNotFound)?;
        if !row.get::<_, bool>(1) {
            let definition: HomeworkDefinition = serde_json::from_value(row.get::<_, Value>(0))?;
            if definition.problems.is_empty() || !valid_definition(&definition) {
                return Err(Error::Invalid.into());
            }
            members.students.sort_unstable();
            members.teachers.sort_unstable();
            let normalized_tiers = super::teaching_workflow::normalize_target_tiers(
                definition.target_tiers.as_deref(),
            )
            .map_err(|_| Error::Invalid)?;
            members.students = super::teaching_workflow::filter_students_by_tiers(
                &mut tx,
                class_id,
                &members.students,
                normalized_tiers.as_deref(),
            )?;
            let bindings: Vec<_> = definition
                .problems
                .iter()
                .map(|problem| (problem.problem_id.as_str(), problem.revision.as_str()))
                .collect();
            if let Err(error) =
                super::catalog::authorize_problem_bindings(&mut tx, actor, &bindings)
            {
                if error.is::<super::catalog::ProblemBindingUnavailable>() {
                    return Err(Error::ProblemNotFound.into());
                }
                return Err(error);
            }
            let problem_ids: Vec<&str> = definition
                .problems
                .iter()
                .map(|p| p.problem_id.as_str())
                .collect();
            let revisions: Vec<&str> = definition
                .problems
                .iter()
                .map(|p| p.revision.as_str())
                .collect();
            let positions: Vec<i16> = (1_i16..=i16::try_from(definition.problems.len())?).collect();
            loop {
                let mut ids = Vec::with_capacity(definition.problems.len());
                for _ in 0..definition.problems.len() {
                    let mut random = [0; 16];
                    OsRng.try_fill_bytes(&mut random)?;
                    ids.push(format!(
                        "homework-question-{}",
                        URL_SAFE_NO_PAD.encode(random)
                    ));
                }
                let inserted = tx.execute(
                    "INSERT INTO public.codenexus_v2_assignments
                         (class_id, assignment_id, problem_id, revision, deadline, students,
                          teachers, homework_id, homework_position, allow_late, target_tiers)
                     SELECT $1, q.id, q.problem_id, q.revision, $5, $6, $7, $8, q.pos, $9, $11
                     FROM unnest($2::text[], $3::text[], $4::text[], $10::smallint[])
                          AS q(id, problem_id, revision, pos)
                     ON CONFLICT (class_id, assignment_id) DO NOTHING",
                    &[
                        &class_id,
                        &ids,
                        &problem_ids,
                        &revisions,
                        &definition.deadline,
                        &members.students,
                        &members.teachers,
                        &homework_id,
                        &definition.allow_late,
                        &positions,
                        &normalized_tiers,
                    ],
                )?;
                if usize::try_from(inserted)? == definition.problems.len() {
                    break;
                }
                // Roll back any partial batch on the improbable 128-bit ID collision before retrying.
                tx.execute(
                    "DELETE FROM public.codenexus_v2_assignments
                     WHERE class_id = $1 AND homework_id = $2",
                    &[&class_id, &homework_id],
                )?;
            }
            tx.execute(
                "UPDATE public.codenexus_v2_homework SET students = $3, teachers = $4, target_tiers = $5
                 WHERE class_id = $1 AND homework_id = $2",
                &[
                    &class_id,
                    &homework_id,
                    &members.students,
                    &members.teachers,
                    &normalized_tiers,
                ],
            )?;
        }
        let (homework, _) =
            load(&mut tx, actor, class_id, homework_id)?.ok_or(Error::ClassNotFound)?;
        tx.commit()?;
        Ok(homework)
    }

    pub fn homework(
        &mut self,
        actor: &Principal,
        class_id: &str,
        homework_id: &str,
    ) -> Result<Option<Homework>> {
        Ok(load(&mut self.client, actor, class_id, homework_id)?.map(|(homework, _)| homework))
    }

    pub fn my_homework(&mut self, actor: &Principal, class_id: &str) -> Result<Vec<Homework>> {
        self.client
            .query(
                READ_HOMEWORK,
                &[
                    &class_id,
                    &actor.id(),
                    &None::<&str>,
                    &(actor.role() == Role::Teacher),
                ],
            )?
            .into_iter()
            .map(|row| decode(class_id, row).map(|(homework, _)| homework))
            .collect()
    }

    pub fn my_homework_grades(
        &mut self,
        actor: &Principal,
        class_id: &str,
        homework_id: &str,
    ) -> Result<Option<Vec<LearnerAssignmentReport>>> {
        if actor.role() != Role::Student
            || class_id.is_empty()
            || class_id.contains('\0')
            || homework_id.is_empty()
            || homework_id.contains('\0')
        {
            return Ok(None);
        }
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let Some((homework, _)) = load(&mut tx, actor, class_id, homework_id)? else {
            return Ok(None);
        };
        let targets: Vec<(&str, i64)> = homework
            .questions
            .iter()
            .map(|q| (q.assignment_id.as_str(), homework.definition.deadline))
            .collect();
        let batched =
            super::teaching::assignment_grades_batch(&mut tx, class_id, &targets, &[actor.id()])?;
        let mut reports = Vec::with_capacity(batched.len());
        for mut rows in batched {
            reports.push(rows.pop().ok_or("missing enrolled learner grade")?);
        }
        tx.commit()?;
        Ok(Some(reports))
    }

    pub fn homework_report(
        &mut self,
        actor: &Principal,
        class_id: &str,
        homework_id: &str,
    ) -> Result<Option<Vec<AssignmentReport>>> {
        if actor.role() != Role::Teacher
            || class_id.is_empty()
            || class_id.contains('\0')
            || homework_id.is_empty()
            || homework_id.contains('\0')
        {
            return Ok(None);
        }
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let Some((homework, Some(students))) = load(&mut tx, actor, class_id, homework_id)? else {
            return Ok(None);
        };
        let students: Vec<_> = students.iter().map(String::as_str).collect();
        let targets: Vec<(&str, i64)> = homework
            .questions
            .iter()
            .map(|q| (q.assignment_id.as_str(), homework.definition.deadline))
            .collect();
        let batched =
            super::teaching::assignment_grades_batch(&mut tx, class_id, &targets, &students)?;
        let mut reports = Vec::with_capacity(homework.questions.len());
        for ((question, problem), learners) in homework
            .questions
            .into_iter()
            .zip(homework.definition.problems)
            .zip(batched)
        {
            reports.push(AssignmentReport {
                class_id: class_id.into(),
                assignment_id: question.assignment_id,
                problem_id: problem.problem_id,
                revision: problem.revision,
                deadline: homework.definition.deadline,
                learners,
            });
        }
        tx.commit()?;
        Ok(Some(reports))
    }

    /// G2: Clone an existing homework set into another class taught by the same teacher.
    #[allow(clippy::too_many_arguments)]
    pub fn clone_homework(
        &mut self,
        actor: &Principal,
        source_class_id: &str,
        source_homework_id: &str,
        target_class_id: &str,
        new_homework_id: &str,
        new_title: Option<&str>,
        new_deadline: Option<i64>,
        publish_now: bool,
    ) -> Result<Homework> {
        let Some((src, _)) = load(&mut self.client, actor, source_class_id, source_homework_id)?
        else {
            return Err(Error::ClassNotFound.into());
        };
        let mut cloned_def = src.definition;
        if let Some(title) = new_title.map(str::trim).filter(|t| !t.is_empty()) {
            cloned_def.title = title.to_owned();
        }
        if let Some(dl) = new_deadline {
            cloned_def.deadline = dl;
        }
        let saved =
            self.save_homework_draft(actor, target_class_id, new_homework_id, &cloned_def)?;
        if publish_now {
            self.publish_homework(actor, target_class_id, new_homework_id)
        } else {
            Ok(saved)
        }
    }
}
