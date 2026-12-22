use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::{
    contest::{AcmProblemStanding, ACM_PENALTY_MINUTES},
    Principal, Result, RunResult, Store,
};
use crate::identity::Role;

#[derive(Debug, Clone, Serialize)]
pub struct VirtualContestSession {
    pub contest_id: String,
    pub learner_id: String,
    pub started_at: i64,
    pub ends_at: i64,
    pub active: bool,
    pub solved: i64,
    pub penalty_minutes: i64,
    pub virtual_rank: Option<i64>,
    pub problem_results: BTreeMap<String, AcmProblemStanding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VirtualContestError {
    NotFound,
    ContestNotEnded,
    Forbidden,
}

impl std::fmt::Display for VirtualContestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for VirtualContestError {}

impl Store {
    /// Start (or restart) a personal virtual contest session on a finished contest.
    /// Virtual submissions always have `contest_official = false` and never affect official standings or Elo.
    pub fn start_virtual_contest(
        &mut self,
        principal: &Principal,
        contest_id: &str,
    ) -> Result<VirtualContestSession> {
        if principal.role() != Role::Student {
            return Err(VirtualContestError::Forbidden.into());
        }
        if contest_id.is_empty() || contest_id.len() > 256 || contest_id.contains('\0') {
            return Err(VirtualContestError::NotFound.into());
        }
        let mut tx = self.client.transaction()?;
        let Some(contest_row) = tx.query_opt(
            "SELECT starts_at, ends_at, floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts
             FROM public.codenexus_v2_contests WHERE contest_id = $1",
            &[&contest_id],
        )?
        else {
            return Err(VirtualContestError::NotFound.into());
        };
        let orig_starts: i64 = contest_row.get(0);
        let orig_ends: i64 = contest_row.get(1);
        let now_ts: i64 = contest_row.get(2);
        if now_ts < orig_ends {
            return Err(VirtualContestError::ContestNotEnded.into());
        }
        let duration = (orig_ends - orig_starts).max(60);
        let v_ends = now_ts + duration;
        // Ensure contest registration exists so unofficial submissions pass FK check without affecting official eligibility.
        tx.execute(
            "INSERT INTO public.codenexus_v2_contest_registrations (contest_id, learner_id)
             VALUES ($1, $2) ON CONFLICT DO NOTHING",
            &[&contest_id, &principal.id()],
        )?;
        tx.execute(
            "INSERT INTO public.codenexus_v2_virtual_sessions (contest_id, learner_id, started_at, ends_at)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (contest_id, learner_id) DO UPDATE
               SET started_at = excluded.started_at, ends_at = excluded.ends_at",
            &[&contest_id, &principal.id(), &now_ts, &v_ends],
        )?;
        tx.commit()?;
        self.get_virtual_contest(principal, contest_id)?
            .ok_or_else(|| VirtualContestError::NotFound.into())
    }

    pub fn get_virtual_contest(
        &mut self,
        principal: &Principal,
        contest_id: &str,
    ) -> Result<Option<VirtualContestSession>> {
        if contest_id.is_empty() || contest_id.len() > 256 || contest_id.contains('\0') {
            return Ok(None);
        }
        let Some(row) = self.client.query_opt(
            "SELECT started_at, ends_at, floor(extract(epoch FROM statement_timestamp()))::bigint
             FROM public.codenexus_v2_virtual_sessions
             WHERE contest_id = $1 AND learner_id = $2",
            &[&contest_id, &principal.id()],
        )?
        else {
            return Ok(None);
        };
        let started_at: i64 = row.get(0);
        let ends_at: i64 = row.get(1);
        let now_ts: i64 = row.get(2);
        let active = now_ts < ends_at;

        let sub_rows = self.client.query(
            "SELECT s.problem_id, s.received_at, t.result
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.contest_id = $1 AND s.learner_id = $2
               AND s.contest_official = false
               AND s.received_at >= $3 AND s.received_at <= $4
               AND t.result IS NOT NULL AND t.result <> '\"system_error\"'::jsonb
             ORDER BY s.received_at ASC, s.id COLLATE \"C\" ASC",
            &[&contest_id, &principal.id(), &started_at, &ends_at],
        )?;
        let mut results: BTreeMap<String, AcmProblemStanding> = BTreeMap::new();
        let mut solved: i64 = 0;
        let mut penalty_minutes: i64 = 0;
        for sr in sub_rows {
            let pid: String = sr.get(0);
            let received_at: i64 = sr.get(1);
            let res: RunResult = serde_json::from_value(sr.get::<_, Value>(2))?;
            let entry = results.entry(pid).or_insert(AcmProblemStanding {
                solved: false,
                wrong_attempts: 0,
                solve_minutes: None,
                first_blood: false,
            });
            if entry.solved {
                continue;
            }
            if res == RunResult::Accepted {
                let mins = ((received_at - started_at).max(0)) / 60;
                entry.solved = true;
                entry.solve_minutes = Some(mins);
                solved += 1;
                penalty_minutes += mins + ACM_PENALTY_MINUTES * entry.wrong_attempts;
            } else {
                entry.wrong_attempts += 1;
            }
        }

        // Compute simulated rank against official scoreboard rows (if accessible).
        let virtual_rank = match self.contest_scoreboard(principal, contest_id)? {
            Some(sb) => {
                let ahead = sb
                    .rows
                    .iter()
                    .filter(|r| {
                        r.learner_id != principal.id()
                            && (r.solved > solved
                                || (r.solved == solved && r.penalty_minutes < penalty_minutes))
                    })
                    .count();
                Some(i64::try_from(ahead).unwrap_or(0) + 1)
            }
            None => None,
        };

        Ok(Some(VirtualContestSession {
            contest_id: contest_id.to_owned(),
            learner_id: principal.id().to_owned(),
            started_at,
            ends_at,
            active,
            solved,
            penalty_minutes,
            virtual_rank,
            problem_results: results,
        }))
    }
}
