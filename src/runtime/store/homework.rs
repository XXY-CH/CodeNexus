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
    valid_text(&definition.title, 256)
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
            for (position, problem) in (1_i16..).zip(definition.problems.iter()) {
                if let Err(error) = super::catalog::authorize_problem_binding(
                    &mut tx,
                    actor,
                    &problem.problem_id,
                    &problem.revision,
                ) {
                    if error.is::<super::catalog::ProblemBindingUnavailable>() {
                        return Err(Error::ProblemNotFound.into());
                    }
                    return Err(error);
                }
                loop {
                    let mut random = [0; 16];
                    OsRng.try_fill_bytes(&mut random)?;
                    let id = format!("homework-question-{}", URL_SAFE_NO_PAD.encode(random));
                    let inserted = tx.execute(
                        "INSERT INTO public.codenexus_v2_assignments
                             (class_id, assignment_id, problem_id, revision, deadline, students,
                              teachers, homework_id, homework_position, allow_late)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                         ON CONFLICT (class_id, assignment_id) DO NOTHING",
                        &[
                            &class_id,
                            &id,
                            &problem.problem_id,
                            &problem.revision,
                            &definition.deadline,
                            &members.students,
                            &members.teachers,
                            &homework_id,
                            &position,
                            &definition.allow_late,
                        ],
                    )?;
                    if inserted == 1 {
                        break;
                    }
                }
            }
            tx.execute(
                "UPDATE public.codenexus_v2_homework SET students = $3, teachers = $4
                 WHERE class_id = $1 AND homework_id = $2",
                &[
                    &class_id,
                    &homework_id,
                    &members.students,
                    &members.teachers,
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
        if actor.role() != Role::Student {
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
        let mut reports = Vec::with_capacity(homework.questions.len());
        for question in homework.questions {
            let mut rows = super::teaching::assignment_grades(
                &mut tx,
                class_id,
                &question.assignment_id,
                homework.definition.deadline,
                &[actor.id()],
            )?;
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
        if actor.role() != Role::Teacher {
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
        let mut reports = Vec::with_capacity(homework.questions.len());
        for (question, problem) in homework
            .questions
            .into_iter()
            .zip(homework.definition.problems)
        {
            let learners = super::teaching::assignment_grades(
                &mut tx,
                class_id,
                &question.assignment_id,
                homework.definition.deadline,
                &students,
            )?;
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
}
