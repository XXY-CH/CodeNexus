use std::collections::BTreeSet;

use serde::Serialize;

use super::{Result, StmtKey, Store};
use crate::ide::FormalSubmission;
use crate::identity::{Principal, Role};
use crate::judging::SubmissionContext;

const REGISTER_CONTEST_SQL: &str =
    "INSERT INTO public.codenexus_v2_contest_registrations (contest_id, learner_id)
     SELECT contest_id, $2 FROM public.codenexus_v2_contests
     WHERE contest_id = $1 AND EXTRACT(EPOCH FROM statement_timestamp()) >= registration_opens_at
       AND EXTRACT(EPOCH FROM statement_timestamp()) < COALESCE(registration_closes_at, ends_at)
       AND public.codenexus_v2_contest_eligible(contest_id, eligibility_policy IS NULL, $2)
     ON CONFLICT (contest_id, learner_id) DO NOTHING";

mod directory;
mod eligibility;
pub(super) use directory::ACM_PENALTY_MINUTES;
pub use directory::{
    ContestFormat, ContestInfo, ContestListing, ContestOptions, ContestProblemVersion, ContestRules,
};
pub use eligibility::{ContestEligibility, ContestRosterAudience};

pub(super) const MICROS_PER_SECOND: i64 = 1_000_000;

#[derive(Debug)]
pub enum ContestError {
    Invalid(&'static str),
    AccessDenied(&'static str),
    Conflict(&'static str),
}

impl std::fmt::Display for ContestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::Invalid(message) | Self::AccessDenied(message) | Self::Conflict(message) => {
                message
            }
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for ContestError {}

pub struct ContestDefinition<'a> {
    pub contest_id: &'a str,
    pub starts_at: i64,
    pub ends_at: i64,
    pub freeze_at: Option<i64>,
    pub problems: &'a [ContestProblem<'a>],
}

pub struct ContestProblem<'a> {
    pub problem_id: &'a str,
    pub revision: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContestScoreboard {
    pub contest_id: String,
    pub frozen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub rows: Vec<ContestScoreboardRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct AcmProblemStanding {
    pub solved: bool,
    pub wrong_attempts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solve_minutes: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_blood: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContestScoreboardRow {
    pub learner_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team_members: Option<Vec<String>>,
    pub rank: i64,
    pub solved: i64,
    pub penalty_minutes: i64,
    /// Sum of per-problem best/final scores for IOI/OI. Omitted on ACM standings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_basis_points: Option<i64>,
    /// Per-problem scores for IOI/OI. Unattempted problems have no entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem_basis_points: Option<std::collections::BTreeMap<String, u16>>,
    /// Per-problem solve status & wrong attempts for ACM. Unattempted problems have no entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem_results: Option<std::collections::BTreeMap<String, AcmProblemStanding>>,
}

#[derive(Clone, Copy)]
pub(super) struct ContestReceipt<'a> {
    pub contest_id: &'a str,
    pub received_at_us: i64,
    pub official: bool,
}

impl Store {
    pub fn publish_contest(
        &mut self,
        principal: &Principal,
        contest: ContestDefinition<'_>,
    ) -> Result<()> {
        self.publish_contest_with_options(principal, contest, ContestOptions::default())
    }

    /// Publish the schedule, rules and problem versions atomically. Times are Unix seconds.
    pub fn publish_contest_with_options(
        &mut self,
        principal: &Principal,
        contest: ContestDefinition<'_>,
        options: ContestOptions<'_>,
    ) -> Result<()> {
        self.publish_contest_with_eligibility(principal, contest, options, ContestEligibility::Open)
    }

    /// Publish an immutable enrollment policy alongside the contest definition.
    pub fn publish_contest_with_eligibility(
        &mut self,
        principal: &Principal,
        contest: ContestDefinition<'_>,
        options: ContestOptions<'_>,
        eligibility: ContestEligibility<'_>,
    ) -> Result<()> {
        if principal.role() != Role::Teacher {
            return Err("contest publication requires an authenticated teacher".into());
        }
        if contest.contest_id.trim().is_empty()
            || contest.contest_id.len() > 256
            || contest.contest_id.contains('\0')
            || contest.starts_at < 0
            || contest.ends_at <= contest.starts_at
            || contest.ends_at > i64::MAX / MICROS_PER_SECOND
            || contest.freeze_at.is_some_and(|freeze_at| {
                freeze_at < contest.starts_at || freeze_at >= contest.ends_at
            })
            || options
                .title
                .is_some_and(|t| t.trim().is_empty() || t.len() > 256 || t.contains('\0'))
            || options.registration_opens_at < 0
            || options.registration_closes_at.unwrap_or(contest.ends_at)
                <= options.registration_opens_at
            || options
                .registration_closes_at
                .is_some_and(|t| t > contest.ends_at)
            || !(1..=5).contains(&options.team_size_max)
            || contest.problems.is_empty()
        {
            return Err(ContestError::Invalid("invalid contest definition").into());
        }

        let mut requested_problems = BTreeSet::new();
        for problem in contest.problems {
            if problem.problem_id.trim().is_empty()
                || problem.problem_id.contains('\0')
                || problem.revision.trim().is_empty()
                || problem.revision.contains('\0')
                || !requested_problems.insert(problem.problem_id)
            {
                return Err(ContestError::Invalid(
                    "contest problem IDs must be unique and include revisions",
                )
                .into());
            }
        }

        let configuration = eligibility.configuration()?;
        let team_size_max = i32::from(options.team_size_max);
        let mut transaction = self.client.transaction()?;
        let params: &[&(dyn postgres::types::ToSql + Sync)] = &[
            &contest.contest_id,
            &principal.id(),
            &contest.starts_at,
            &contest.ends_at,
            &contest.freeze_at,
            &options.title,
            &options.registration_opens_at,
            &options.registration_closes_at,
            &options.spectator_scoreboard,
            &options.format.as_str(),
            &configuration,
            &team_size_max,
            &options.allow_hacks,
            &options.auto_unfreeze,
        ];
        let inserted = transaction.execute(
            "INSERT INTO public.codenexus_v2_contests
                 (contest_id, organizer_id, starts_at, ends_at, freeze_at, title,
                  registration_opens_at, registration_closes_at, spectator_scoreboard, format,
                  eligibility_policy, team_size_max, allow_hacks, auto_unfreeze)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) ON CONFLICT (contest_id) DO NOTHING",
            params,
        )?;
        if inserted == 1 {
            eligibility.snapshot(&mut transaction, principal, contest.contest_id)?;
            let bindings: Vec<_> = contest
                .problems
                .iter()
                .map(|problem| (problem.problem_id, problem.revision))
                .collect();
            super::catalog::authorize_problem_bindings(&mut transaction, principal, &bindings)
                .map_err(|error| {
                    if error.is::<super::catalog::ProblemBindingUnavailable>() {
                        ContestError::AccessDenied(
                            "problem revision is unavailable for publication",
                        )
                        .into()
                    } else {
                        error
                    }
                })?;
            let problem_ids: Vec<_> = contest.problems.iter().map(|p| p.problem_id).collect();
            let revisions: Vec<_> = contest.problems.iter().map(|p| p.revision).collect();
            transaction.execute(
                "INSERT INTO public.codenexus_v2_contest_problems
                     (contest_id, problem_id, revision)
                 SELECT $1, problem_id, revision
                 FROM unnest($2::text[], $3::text[]) AS t(problem_id, revision)",
                &[&contest.contest_id, &problem_ids, &revisions],
            )?;
        } else {
            let identical: bool = transaction
                .query_one(
                    "SELECT organizer_id = $2 AND starts_at = $3 AND ends_at = $4
                            AND freeze_at IS NOT DISTINCT FROM $5 AND title IS NOT DISTINCT FROM $6
                            AND registration_opens_at = $7 AND registration_closes_at IS NOT DISTINCT FROM $8
                            AND spectator_scoreboard = $9 AND format = $10
                            AND eligibility_policy IS NOT DISTINCT FROM $11
                            AND team_size_max = $12 AND allow_hacks = $13 AND auto_unfreeze = $14
                     FROM public.codenexus_v2_contests WHERE contest_id = $1",
                    params,
                )?
                .get(0);
            if !identical {
                return Err(
                    ContestError::Conflict("contest already exists with different data").into(),
                );
            }
            let rows = transaction.query(
                "SELECT problem_id, revision FROM public.codenexus_v2_contest_problems
                 WHERE contest_id = $1",
                &[&contest.contest_id],
            )?;
            let existing: BTreeSet<(&str, &str)> =
                rows.iter().map(|row| (row.get(0), row.get(1))).collect();
            let requested = contest
                .problems
                .iter()
                .map(|problem| (problem.problem_id, problem.revision))
                .collect();
            if existing != requested {
                return Err(ContestError::Conflict(
                    "contest already exists with different problem versions",
                )
                .into());
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn register_contest(&mut self, principal: &Principal, contest_id: &str) -> Result<()> {
        if principal.role() != Role::Student {
            return Err("contest registration requires an authenticated student".into());
        }
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestError::Conflict("contest registration is unavailable").into());
        }
        let stmt = self.prepare_cached(StmtKey::RegisterContest, REGISTER_CONTEST_SQL)?;
        let inserted = self
            .client
            .execute(&stmt, &[&contest_id, &principal.id()])?;
        if inserted == 1 {
            return Ok(());
        }
        // Only issue a second read when no row was inserted (idempotent retry,
        // concurrent winner, closed window, or ineligible learner).
        if self
            .client
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                 WHERE contest_id = $1 AND learner_id = $2",
                &[&contest_id, &principal.id()],
            )?
            .is_none()
        {
            return Err(ContestError::Conflict("contest registration is unavailable").into());
        }
        Ok(())
    }

    pub fn enqueue_contest(
        &mut self,
        principal: &Principal,
        formal: &FormalSubmission,
    ) -> Result<()> {
        let submission = formal.submission();
        let SubmissionContext::Contest { contest_id } = submission.context() else {
            return Err("contest context required".into());
        };
        if principal.role() != Role::Student || principal.id() != submission.learner_id() {
            return Err("contest submissions require an authenticated student".into());
        }

        let mut transaction = self.client.transaction()?;
        let receipt = transaction.query_opt(
            "SELECT (EXTRACT(EPOCH FROM statement_timestamp()) * 1000000)::bigint,
                    EXTRACT(EPOCH FROM statement_timestamp()) < contest.ends_at
             FROM public.codenexus_v2_contests AS contest
             JOIN public.codenexus_v2_active_contest_registrations AS registration USING (contest_id)
             JOIN public.codenexus_v2_contest_problems AS problem USING (contest_id)
             WHERE contest_id = $1 AND registration.learner_id = $2 AND problem.problem_id = $3
               AND problem.revision = $4
               AND EXTRACT(EPOCH FROM statement_timestamp()) >= contest.starts_at",
            &[
                contest_id,
                &principal.id(),
                &submission.problem_id(),
                &formal.problem_revision(),
            ],
        )?;
        let Some(receipt) = receipt else {
            return Err("submission does not match a started contest and registration".into());
        };
        Self::enqueue_in_scope(
            &mut transaction,
            formal,
            None,
            None,
            Some(ContestReceipt {
                contest_id,
                received_at_us: receipt.get(0),
                official: receipt.get(1),
            }),
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn is_problem_in_active_contest(&mut self, problem_id: &str) -> Result<bool> {
        if problem_id.is_empty() || problem_id.contains('\0') {
            return Ok(false);
        }
        let active: bool = self
            .client
            .query_one(
                "SELECT EXISTS (
                     SELECT 1
                     FROM public.codenexus_v2_contest_problems cp
                     JOIN public.codenexus_v2_contests c ON c.contest_id = cp.contest_id
                     WHERE cp.problem_id = $1
                       AND floor(extract(epoch FROM statement_timestamp()))::bigint
                           BETWEEN c.starts_at AND c.ends_at
                 )",
                &[&problem_id],
            )?
            .get(0);
        Ok(active)
    }

    pub fn unfreeze_contest(&mut self, principal: &Principal, contest_id: &str) -> Result<()> {
        if principal.role() != Role::Teacher {
            return Err("only the contest organizer can unfreeze the scoreboard".into());
        }
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestError::Conflict(
                "only the organizer of an ended contest can unfreeze its scoreboard",
            )
            .into());
        }
        let updated = self.client.execute(
            "UPDATE public.codenexus_v2_contests
             SET unfrozen = true,
                 standings_revision = CASE WHEN unfrozen THEN standings_revision
                                           ELSE standings_revision + 1 END
             WHERE contest_id = $1 AND organizer_id = $2
               AND EXTRACT(EPOCH FROM statement_timestamp()) >= ends_at",
            &[&contest_id, &principal.id()],
        )?;
        if updated == 0 {
            return Err(ContestError::Conflict(
                "only the organizer of an ended contest can unfreeze its scoreboard",
            )
            .into());
        }
        Ok(())
    }

    /// Background lifecycle scheduler: idempotently unfreeze/settle ended contests
    /// with `auto_unfreeze = true` (frozen ACM/IOI scoreboards or OI final reveal).
    pub fn auto_settle_ended_contests(&mut self) -> Result<Vec<String>> {
        let rows = self.client.query(
            "UPDATE public.codenexus_v2_contests
             SET unfrozen = true,
                 standings_revision = standings_revision + 1
             WHERE auto_unfreeze = true
               AND unfrozen = false
               AND EXTRACT(EPOCH FROM statement_timestamp()) >= ends_at
               AND (freeze_at IS NOT NULL OR format = 'OI')
             RETURNING contest_id",
            &[],
        )?;
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }
}
