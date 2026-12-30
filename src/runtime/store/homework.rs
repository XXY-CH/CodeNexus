//! Core read-only homework access for students and classroom continuity during Teaching outages.
//! All homework draft/publish/clone/report writes live exclusively in `codenexus-teaching`.

use postgres::{GenericClient, IsolationLevel, Row};
use serde::{Deserialize, Serialize};

use super::{LearnerAssignmentReport, Result, Store};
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
           ARRAY(SELECT a.assignment_id FROM public.codenexus_v2_core_proj_assignments a
                 WHERE a.class_id = h.class_id AND a.homework_id = h.homework_id
                 ORDER BY a.homework_position)
    FROM public.codenexus_v2_core_proj_homework h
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

impl Store {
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
}
