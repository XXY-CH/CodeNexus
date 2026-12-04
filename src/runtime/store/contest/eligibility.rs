use std::collections::BTreeSet;

use postgres::Transaction;
use serde_json::{json, Value};

use super::{Principal, Result};
use crate::roster::{ClassLabel, RosterScope};
use crate::runtime::store::school::{grade_number, lock_school};

#[derive(Clone, Copy, Debug, Default)]
pub enum ContestEligibility<'a> {
    #[default]
    Open,
    Restricted {
        roster: Option<ContestRosterAudience<'a>>,
        invited_students: &'a [&'a str],
    },
}

#[derive(Clone, Copy, Debug)]
pub enum ContestRosterAudience<'a> {
    School {
        school_id: &'a str,
        academic_year: u32,
    },
    Grade(&'a RosterScope),
    Class(&'a RosterScope, ClassLabel),
}

impl<'a> ContestRosterAudience<'a> {
    fn filters(self) -> (&'a str, i64, Option<i16>, Option<String>) {
        match self {
            Self::School {
                school_id,
                academic_year,
            } => (school_id, i64::from(academic_year), None, None),
            Self::Grade(scope) | Self::Class(scope, _) => (
                scope.school_id.as_str(),
                i64::from(scope.academic_year),
                Some(grade_number(scope.grade)),
                match self {
                    Self::Class(_, label) => Some(label.to_string()),
                    _ => None,
                },
            ),
        }
    }

    fn snapshot(
        &self,
        tx: &mut Transaction<'_>,
        organizer: &Principal,
        contest_id: &str,
    ) -> Result<()> {
        let (school_id, year, grade, label) = self.filters();
        lock_school(tx, school_id)?;

        let candidates = "FROM public.codenexus_v2_school_rosters r
            CROSS JOIN LATERAL jsonb_array_elements(r.classes) c(members)
            WHERE r.school_id = $1 AND r.academic_year = $2
                AND ($3::smallint IS NULL OR r.grade = $3)
                AND ($4::text IS NULL OR c.members->>0 = $4)";
        let allowed = tx
            .query_one(
                &format!(
                    "SELECT EXISTS (SELECT 1 {candidates}
                  AND (EXISTS (SELECT 1 FROM public.codenexus_v2_school_admins a
                               WHERE a.school_id = $1 AND a.teacher_id = $5)
                       OR ($4 IS NOT NULL AND (c.members->2) ? $5)))
                  AND EXISTS (SELECT 1 FROM public.codenexus_v2_accounts
                              WHERE id = $5 AND role = 'teacher' AND enabled)"
                ),
                &[&school_id, &year, &grade, &label, &organizer.id()],
            )?
            .get::<_, bool>(0);
        if !allowed {
            return Err("contest roster audience is unavailable to this teacher".into());
        }
        tx.execute(
            &format!(
                "INSERT INTO public.codenexus_v2_contest_eligible_students (contest_id, learner_id)
                 SELECT $5, learner.id
                 FROM (SELECT c.members->1 AS students {candidates}) AS classes
                 CROSS JOIN LATERAL jsonb_array_elements_text(classes.students) learner(id)
                 ON CONFLICT DO NOTHING"
            ),
            &[&school_id, &year, &grade, &label, &contest_id],
        )?;
        Ok(())
    }
}

impl ContestEligibility<'_> {
    pub(super) fn configuration(self) -> Result<Option<Value>> {
        let Self::Restricted {
            roster,
            invited_students,
        } = self
        else {
            return Ok(None);
        };
        if (roster.is_none() && invited_students.is_empty())
            || invited_students
                .iter()
                .any(|id| id.trim().is_empty() || id.contains('\0'))
        {
            return Err("invalid contest eligibility".into());
        }
        let invitations: BTreeSet<_> = invited_students.iter().copied().collect();
        Ok(Some(json!({
            "roster": roster.map(|audience| audience.filters()),
            "invited_students": invitations,
        })))
    }

    pub(super) fn snapshot(
        self,
        tx: &mut Transaction<'_>,
        organizer: &Principal,
        contest_id: &str,
    ) -> Result<()> {
        if let Self::Restricted {
            roster,
            invited_students,
        } = self
        {
            if let Some(audience) = roster {
                audience.snapshot(tx, organizer, contest_id)?;
            }
            tx.execute(
                "INSERT INTO public.codenexus_v2_contest_eligible_students (contest_id, learner_id)
                 SELECT $1, unnest($2::text[]) ON CONFLICT DO NOTHING",
                &[&contest_id, &invited_students],
            )?;
        }
        Ok(())
    }
}
