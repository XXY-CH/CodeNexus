use std::collections::BTreeSet;

use postgres::Transaction;
use serde_json::{json, Value};

use super::ContestError;
use super::{Principal, Result, Role, Store};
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

        let candidates = "FROM public.codenexus_v2_core_proj_school_rosters r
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
            return Err(ContestError::AccessDenied(
                "contest roster audience is unavailable to this teacher",
            )
            .into());
        }
        tx.execute(
            &format!(
                "INSERT INTO public.codenexus_v2_contest_eligible_students
                     (contest_id, learner_id, invitation_pending)
                 SELECT $5, learner.id, false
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
            return Err(ContestError::Invalid("invalid contest eligibility").into());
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
            let invitations: Vec<_> = invited_students
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let accounts = tx.query(
                "SELECT id FROM public.codenexus_v2_accounts
                 WHERE id = ANY($1) AND enabled AND role = 'student' ORDER BY id FOR SHARE",
                &[&invitations],
            )?;
            if accounts.len() != invitations.len() {
                return Err(ContestError::Invalid(
                    "contest invitations require existing enabled student accounts",
                )
                .into());
            }
            if let Some(audience) = roster {
                audience.snapshot(tx, organizer, contest_id)?;
            }
            tx.execute(
                "INSERT INTO public.codenexus_v2_contest_eligible_students
                     (contest_id, learner_id, invitation_pending)
                 SELECT $1, invite.id, false FROM unnest($2::text[]) invite(id)
                 ON CONFLICT DO NOTHING",
                &[&contest_id, &invitations],
            )?;
        }
        Ok(())
    }
}

impl Store {
    /// List the legacy explicit invites that require this organizer's confirmation.
    pub fn pending_contest_invitations(
        &mut self,
        organizer: &Principal,
        contest_id: &str,
    ) -> Result<Vec<String>> {
        if organizer.role() != Role::Teacher {
            return Err("contest invitation review is unavailable".into());
        }
        let rows = self.client.query(
            "SELECT s.learner_id FROM public.codenexus_v2_contests c
             JOIN public.codenexus_v2_accounts a ON a.id = c.organizer_id
             JOIN public.codenexus_v2_contest_eligible_students s USING (contest_id)
             WHERE c.contest_id = $1 AND a.id = $2 AND a.role = 'teacher' AND a.enabled
               AND s.invitation_pending AND (c.eligibility_policy->'invited_students') ? s.learner_id
             ORDER BY s.learner_id",
            &[&contest_id, &organizer.id()],
        )?;
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }

    /// Restore a legacy invitation after verifying that the account belongs to the intended student.
    pub fn confirm_contest_invitation(
        &mut self,
        organizer: &Principal,
        contest_id: &str,
        learner_id: &str,
    ) -> Result<()> {
        if organizer.role() != Role::Teacher || learner_id.contains('\0') {
            return Err(ContestError::AccessDenied(
                "contest invitation confirmation is unavailable",
            )
            .into());
        }
        let mut tx = self.client.transaction()?;
        let accounts = tx.query(
            "SELECT id FROM public.codenexus_v2_accounts
             WHERE enabled AND ((id = $1 AND role = 'teacher') OR (id = $2 AND role = 'student'))
             ORDER BY id FOR SHARE",
            &[&organizer.id(), &learner_id],
        )?;
        if accounts.len() != 2 {
            return Err(ContestError::AccessDenied(
                "contest invitation confirmation is unavailable",
            )
            .into());
        }
        let invitation = tx
            .query_opt(
                "SELECT s.invitation_pending FROM public.codenexus_v2_contests c
             JOIN public.codenexus_v2_contest_eligible_students s USING (contest_id)
             WHERE c.contest_id = $1 AND c.organizer_id = $2 AND s.learner_id = $3
               AND (c.eligibility_policy->'invited_students') ? s.learner_id
             FOR UPDATE OF s",
                &[&contest_id, &organizer.id(), &learner_id],
            )?
            .ok_or(ContestError::AccessDenied(
                "contest invitation confirmation is unavailable",
            ))?;
        if invitation.get::<_, bool>(0) {
            tx.execute(
                "UPDATE public.codenexus_v2_contest_eligible_students SET invitation_pending = false
                 WHERE contest_id = $1 AND learner_id = $2",
                &[&contest_id, &learner_id],
            )?;
            tx.execute(
                "UPDATE public.codenexus_v2_contests SET standings_revision = standings_revision + 1
                 WHERE contest_id = $1",
                &[&contest_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
