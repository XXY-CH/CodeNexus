//! Phase D (D1–D5): Team contests, OI post-contest reveal support, scoreboard replay,
//! hack & post-contest system test rejudge, and contest grade appeals & arbitration.

use std::collections::BTreeMap;

use postgres::{GenericClient, IsolationLevel};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::catalog::problem_similarity::SavedReference;
use super::collaboration::{generate_random_code, push_notification_tx};
use super::contest::ACM_PENALTY_MINUTES;
use super::{limits_from_row, Result, RunResult, Store};
use crate::ide::Language;
use crate::identity::{Principal, Role};
use crate::runtime::runner::ExecutionLimits;
use crate::runtime::TestCase;

const MAX_TEAM_NAME_CHARS: usize = 80;
const MAX_HACK_INPUT_BYTES: usize = 256 * 1024;
const MAX_APPEAL_REASON_CHARS: usize = 2000;
const MAX_RULING_NOTE_CHARS: usize = 2000;
const MAX_REPLAY_EVENTS: i64 = 20_000;

#[derive(Debug)]
pub enum ContestAdvancedError {
    Forbidden,
    NotFound,
    InvalidInput(&'static str),
    Conflict(&'static str),
}

impl std::fmt::Display for ContestAdvancedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Forbidden => f.write_str("forbidden"),
            Self::NotFound => f.write_str("not_found"),
            Self::InvalidInput(code) | Self::Conflict(code) => f.write_str(code),
        }
    }
}

impl std::error::Error for ContestAdvancedError {}

// ── D1: Team Contests ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContestTeamMember {
    pub learner_id: String,
    pub display_name: String,
    pub joined_at: i64,
    pub is_captain: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContestTeam {
    pub team_id: String,
    pub contest_id: String,
    pub name: String,
    pub captain_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invite_code: Option<String>,
    pub created_at: i64,
    pub members: Vec<ContestTeamMember>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContestTeamsResponse {
    pub contest_id: String,
    pub team_size_max: i32,
    pub roster_locked: bool,
    pub my_team: Option<ContestTeam>,
    pub teams: Vec<ContestTeam>,
}

// ── D3: Scoreboard Dynamic Replay ───────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReplayEntrant {
    pub entrant_id: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReplayEvent {
    pub submission_id: String,
    pub elapsed_sec: i64,
    pub minute: i64,
    pub entrant_id: String,
    pub entrant_name: String,
    pub problem_id: String,
    pub verdict: String,
    pub score_basis_points: u16,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContestScoreboardReplay {
    pub contest_id: String,
    pub format: String,
    pub starts_at: i64,
    pub ends_at: i64,
    pub duration_minutes: i64,
    pub penalty_minutes: i64,
    pub problems: Vec<String>,
    pub entrants: Vec<ReplayEntrant>,
    pub events: Vec<ReplayEvent>,
}

// ── D4: Hack & System Test Rejudge ──────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContestHackRecord {
    pub id: i64,
    pub contest_id: String,
    pub problem_id: String,
    pub revision: String,
    pub hacker_id: String,
    pub target_submission_id: String,
    pub target_learner_id: String,
    pub status: String,
    pub verdict: Option<String>,
    pub detail: String,
    pub appended_to_tests: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hack_input_preview: Option<String>,
    pub created_at: i64,
    pub judged_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct HackableTarget {
    pub submission_id: String,
    pub problem_id: String,
    pub revision: String,
    pub learner_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    pub language: String,
    pub received_at: i64,
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct HackClaim {
    lease_until: std::time::SystemTime,
    pub hack_id: i64,
    pub contest_id: String,
    pub problem_id: String,
    pub revision: String,
    pub hacker_id: String,
    pub target_submission_id: String,
    pub target_learner_id: String,
    pub target_language: Language,
    pub target_source: String,
    pub hack_input: String,
    pub references: Vec<SavedReference>,
    pub checker_source: Option<String>,
    pub limits: ExecutionLimits,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContestRejudgeResult {
    pub contest_id: String,
    pub requeued: usize,
    pub hack_cases_active: usize,
}

// ── D5: Contest Grade Appeals & Arbitration ─────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContestAppealRecord {
    pub id: i64,
    pub contest_id: String,
    pub submission_id: String,
    pub problem_id: String,
    pub revision: String,
    pub language: String,
    pub submission_result: Option<String>,
    pub score_basis_points: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submission_source: Option<String>,
    pub appellant_id: String,
    pub reason: String,
    pub status: String,
    pub ruling_note: String,
    pub judge_id: Option<String>,
    pub rejudge_triggered: bool,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
}

fn valid_text(value: &str, max_chars: usize, allow_empty: bool) -> bool {
    if value.contains('\0') || value.chars().count() > max_chars {
        return false;
    }
    allow_empty || !value.trim().is_empty()
}

fn check_results_visible(
    organizer: bool,
    format: &str,
    unfrozen: bool,
    freeze_at: Option<i64>,
    now: i64,
) -> Result<()> {
    if organizer || unfrozen {
        return Ok(());
    }
    if format == "OI" {
        return Err(ContestAdvancedError::Conflict("oi_results_hidden").into());
    }
    if freeze_at.is_some_and(|start| now >= start) {
        return Err(ContestAdvancedError::Conflict("scoreboard_frozen").into());
    }
    Ok(())
}

fn now_epoch(client: &mut impl GenericClient) -> Result<i64> {
    Ok(client
        .query_one(
            "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
            &[],
        )?
        .get(0))
}

fn requeue_submission_tx(client: &mut impl GenericClient, submission_id: &str) -> Result<bool> {
    let Some(row) = client.query_opt(
        "SELECT language FROM public.codenexus_v2_submissions WHERE id = $1",
        &[&submission_id],
    )?
    else {
        return Ok(false);
    };
    let lang: String = row.get(0);
    let table = if lang == "python3" {
        "public.codenexus_v2_tasks"
    } else {
        "public.codenexus_v2_cpp_tasks"
    };
    let updated = client.execute(
        &format!(
            "UPDATE {table}
             SET result = NULL,
                 partial_score = NULL,
                 queued_at = clock_timestamp(),
                 lease_until = CASE WHEN attempt = 0 THEN NULL ELSE '-infinity'::timestamptz END
             WHERE submission_id = $1"
        ),
        &[&submission_id],
    )?;
    Ok(updated > 0)
}

fn load_teams_tx(
    client: &mut impl GenericClient,
    viewer: &Principal,
    contest_id: &str,
    is_organizer: bool,
) -> Result<(Vec<ContestTeam>, Option<ContestTeam>)> {
    let team_rows = client.query(
        "SELECT team_id, contest_id, name, captain_id, invite_code, created_at
         FROM public.codenexus_v2_contest_teams
         WHERE contest_id = $1
         ORDER BY created_at ASC, team_id COLLATE \"C\" ASC",
        &[&contest_id],
    )?;
    let member_rows = client.query(
        "SELECT m.team_id, m.learner_id,
                COALESCE(NULLIF(btrim(n.display_name), ''), m.learner_id) AS display_name,
                m.joined_at, t.captain_id = m.learner_id AS is_captain
         FROM public.codenexus_v2_contest_team_members m
         JOIN public.codenexus_v2_contest_teams t ON t.team_id = m.team_id
         LEFT JOIN public.codenexus_v2_practice_ranking_names n ON n.account_id = m.learner_id
         WHERE m.contest_id = $1
         ORDER BY m.joined_at ASC, m.learner_id COLLATE \"C\" ASC",
        &[&contest_id],
    )?;
    let mut members_by_team: BTreeMap<String, Vec<ContestTeamMember>> = BTreeMap::new();
    for mr in member_rows {
        let tid: String = mr.get(0);
        members_by_team
            .entry(tid)
            .or_default()
            .push(ContestTeamMember {
                learner_id: mr.get(1),
                display_name: mr.get(2),
                joined_at: mr.get(3),
                is_captain: mr.get(4),
            });
    }
    let mut teams = Vec::with_capacity(team_rows.len());
    let mut my_team = None;
    for tr in team_rows {
        let tid: String = tr.get(0);
        let members = members_by_team.remove(&tid).unwrap_or_default();
        let is_member = members.iter().any(|m| m.learner_id == viewer.id());
        let invite_code = if is_organizer || is_member {
            Some(tr.get::<_, String>(4))
        } else {
            None
        };
        let team = ContestTeam {
            team_id: tid,
            contest_id: tr.get(1),
            name: tr.get(2),
            captain_id: tr.get(3),
            invite_code,
            created_at: tr.get(5),
            members,
        };
        if is_member {
            my_team = Some(team.clone());
        }
        teams.push(team);
    }
    Ok((teams, my_team))
}

impl Store {
    // ── D1: Team Contests ───────────────────────────────────────────────────

    pub fn list_contest_teams(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
    ) -> Result<ContestTeamsResponse> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let Some(row) = self.client.query_opt(
            "SELECT organizer_id, starts_at, team_size_max,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1 AND (
                 spectator_scoreboard OR ($3 AND organizer_id = $2)
                 OR ($4 AND public.codenexus_v2_contest_eligible(contest_id, eligibility_policy IS NULL, $2))
             )",
            &[&contest_id, &viewer.id(), &(viewer.role() == Role::Teacher), &(viewer.role() == Role::Student)],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = row.get(0);
        let starts_at: i64 = row.get(1);
        let team_size_max: i32 = row.get(2);
        let now_ts: i64 = row.get(3);
        let is_organizer = viewer.role() == Role::Teacher && organizer_id == viewer.id();
        let (teams, my_team) = load_teams_tx(&mut self.client, viewer, contest_id, is_organizer)?;
        Ok(ContestTeamsResponse {
            contest_id: contest_id.to_owned(),
            team_size_max,
            roster_locked: now_ts >= starts_at,
            my_team,
            teams,
        })
    }

    pub fn create_contest_team(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        name: &str,
    ) -> Result<ContestTeam> {
        if actor.role() != Role::Student {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        let name = name.trim();
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || !valid_text(name, MAX_TEAM_NAME_CHARS, false)
        {
            return Err(ContestAdvancedError::InvalidInput("invalid_team_name").into());
        }
        let mut tx = self.client.transaction()?;
        let Some(crow) = tx.query_opt(
            "SELECT starts_at, ends_at, registration_opens_at,
                    COALESCE(registration_closes_at, ends_at) AS reg_closes_at,
                    team_size_max,
                    public.codenexus_v2_contest_eligible(contest_id, eligibility_policy IS NULL, $2) AS eligible,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1
             FOR NO KEY UPDATE",
            &[&contest_id, &actor.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let starts_at: i64 = crow.get(0);
        let reg_opens: i64 = crow.get(2);
        let reg_closes: i64 = crow.get(3);
        let team_size_max: i32 = crow.get(4);
        let eligible: bool = crow.get(5);
        let now_ts: i64 = crow.get(6);

        if team_size_max <= 1 {
            return Err(ContestAdvancedError::InvalidInput("teams_not_enabled").into());
        }
        if now_ts >= starts_at {
            return Err(ContestAdvancedError::Conflict("team_roster_locked").into());
        }
        if !eligible || now_ts < reg_opens || now_ts >= reg_closes {
            return Err(ContestAdvancedError::Conflict("registration_unavailable").into());
        }
        let already = tx.query_opt(
            "SELECT team_id FROM public.codenexus_v2_contest_team_members
             WHERE contest_id = $1 AND learner_id = $2",
            &[&contest_id, &actor.id()],
        )?;
        if already.is_some() {
            return Err(ContestAdvancedError::Conflict("already_in_team").into());
        }
        let dup_name = tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_contest_teams
             WHERE contest_id = $1 AND lower(btrim(name)) = lower($2)",
            &[&contest_id, &name],
        )?;
        if dup_name.is_some() {
            return Err(ContestAdvancedError::Conflict("team_name_taken").into());
        }

        // Auto-register student for the contest.
        tx.execute(
            "INSERT INTO public.codenexus_v2_contest_registrations (contest_id, learner_id)
             VALUES ($1, $2) ON CONFLICT DO NOTHING",
            &[&contest_id, &actor.id()],
        )?;

        let team_id = generate_random_code("team-", 10)?;
        let invite_code = generate_random_code("TM", 8)?;
        tx.execute(
            "INSERT INTO public.codenexus_v2_contest_teams
                 (team_id, contest_id, name, captain_id, invite_code, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                &team_id,
                &contest_id,
                &name,
                &actor.id(),
                &invite_code,
                &now_ts,
            ],
        )?;
        if tx.execute(
            "INSERT INTO public.codenexus_v2_contest_team_members
                 (contest_id, team_id, learner_id, joined_at)
             VALUES ($1, $2, $3, $4) ON CONFLICT (contest_id, learner_id) DO NOTHING",
            &[&contest_id, &team_id, &actor.id(), &now_ts],
        )? == 0
        {
            return Err(ContestAdvancedError::Conflict("already_in_team").into());
        }
        let (teams, _) = load_teams_tx(&mut tx, actor, contest_id, false)?;
        tx.commit()?;
        teams
            .into_iter()
            .find(|t| t.team_id == team_id)
            .ok_or_else(|| ContestAdvancedError::NotFound.into())
    }

    pub fn join_contest_team(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        invite_code: &str,
    ) -> Result<ContestTeam> {
        if actor.role() != Role::Student {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        let code = invite_code.trim().to_ascii_uppercase();
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || code.len() < 4
            || code.len() > 32
            || code.contains('\0')
        {
            return Err(ContestAdvancedError::InvalidInput("invalid_invite_code").into());
        }
        let mut tx = self.client.transaction()?;
        let Some(crow) = tx.query_opt(
            "SELECT starts_at, registration_opens_at,
                    COALESCE(registration_closes_at, ends_at) AS reg_closes_at,
                    team_size_max,
                    public.codenexus_v2_contest_eligible(contest_id, eligibility_policy IS NULL, $2) AS eligible,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1
             FOR SHARE",
            &[&contest_id, &actor.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let starts_at: i64 = crow.get(0);
        let reg_opens: i64 = crow.get(1);
        let reg_closes: i64 = crow.get(2);
        let team_size_max: i32 = crow.get(3);
        let eligible: bool = crow.get(4);
        let now_ts: i64 = crow.get(5);

        if team_size_max <= 1 {
            return Err(ContestAdvancedError::InvalidInput("teams_not_enabled").into());
        }
        if now_ts >= starts_at {
            return Err(ContestAdvancedError::Conflict("team_roster_locked").into());
        }
        if !eligible || now_ts < reg_opens || now_ts >= reg_closes {
            return Err(ContestAdvancedError::Conflict("registration_unavailable").into());
        }

        let Some(trow) = tx.query_opt(
            "SELECT team_id, name, captain_id
             FROM public.codenexus_v2_contest_teams
             WHERE contest_id = $1 AND upper(invite_code) = $2
             FOR UPDATE",
            &[&contest_id, &code],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let team_id: String = trow.get(0);
        let team_name: String = trow.get(1);
        let captain_id: String = trow.get(2);

        if let Some(existing) = tx.query_opt(
            "SELECT team_id FROM public.codenexus_v2_contest_team_members
             WHERE contest_id = $1 AND learner_id = $2",
            &[&contest_id, &actor.id()],
        )? {
            let existing_tid: String = existing.get(0);
            if existing_tid != team_id {
                return Err(ContestAdvancedError::Conflict("already_in_team").into());
            }
            let (teams, _) = load_teams_tx(&mut tx, actor, contest_id, false)?;
            tx.commit()?;
            return teams
                .into_iter()
                .find(|t| t.team_id == team_id)
                .ok_or_else(|| ContestAdvancedError::NotFound.into());
        }

        let current_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_contest_team_members WHERE team_id = $1",
                &[&team_id],
            )?
            .get(0);
        if current_count >= i64::from(team_size_max) {
            return Err(ContestAdvancedError::Conflict("team_full").into());
        }

        tx.execute(
            "INSERT INTO public.codenexus_v2_contest_registrations (contest_id, learner_id)
             VALUES ($1, $2) ON CONFLICT DO NOTHING",
            &[&contest_id, &actor.id()],
        )?;
        if tx.execute(
            "INSERT INTO public.codenexus_v2_contest_team_members
                 (contest_id, team_id, learner_id, joined_at)
             VALUES ($1, $2, $3, $4) ON CONFLICT (contest_id, learner_id) DO NOTHING",
            &[&contest_id, &team_id, &actor.id(), &now_ts],
        )? == 0
        {
            return Err(ContestAdvancedError::Conflict("already_in_team").into());
        }
        if captain_id != actor.id() {
            let _ = push_notification_tx(
                &mut tx,
                &captain_id,
                "contest_team",
                &format!("新队员加入队伍「{team_name}」"),
                &format!(
                    "{} 已通过邀请码加入竞赛 {} 的队伍。",
                    actor.id(),
                    contest_id
                ),
                &format!("#view=contest-room&contest={contest_id}&ctab=teams"),
            );
        }
        let (teams, _) = load_teams_tx(&mut tx, actor, contest_id, false)?;
        tx.commit()?;
        teams
            .into_iter()
            .find(|t| t.team_id == team_id)
            .ok_or_else(|| ContestAdvancedError::NotFound.into())
    }

    pub fn leave_contest_team(&mut self, actor: &Principal, contest_id: &str) -> Result<()> {
        if actor.role() != Role::Student {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let mut tx = self.client.transaction()?;
        let Some(crow) = tx.query_opt(
            "SELECT starts_at, floor(extract(epoch FROM statement_timestamp()))::bigint
             FROM public.codenexus_v2_contests WHERE contest_id = $1 FOR SHARE",
            &[&contest_id],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let starts_at: i64 = crow.get(0);
        let now_ts: i64 = crow.get(1);
        if now_ts >= starts_at {
            return Err(ContestAdvancedError::Conflict("team_roster_locked").into());
        }
        let Some(mrow) = tx.query_opt(
            "SELECT m.team_id, t.captain_id
             FROM public.codenexus_v2_contest_team_members m
             JOIN public.codenexus_v2_contest_teams t ON t.team_id = m.team_id
             WHERE m.contest_id = $1 AND m.learner_id = $2
             FOR UPDATE OF t",
            &[&contest_id, &actor.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let team_id: String = mrow.get(0);
        let captain_id: String = mrow.get(1);
        tx.execute(
            "DELETE FROM public.codenexus_v2_contest_team_members
             WHERE team_id = $1 AND learner_id = $2",
            &[&team_id, &actor.id()],
        )?;
        let next_member = tx.query_opt(
            "SELECT learner_id FROM public.codenexus_v2_contest_team_members
             WHERE team_id = $1
             ORDER BY joined_at ASC, learner_id COLLATE \"C\" ASC
             LIMIT 1",
            &[&team_id],
        )?;
        match next_member {
            None => {
                tx.execute(
                    "DELETE FROM public.codenexus_v2_contest_teams WHERE team_id = $1",
                    &[&team_id],
                )?;
            }
            Some(row) if captain_id == actor.id() => {
                let new_captain: String = row.get(0);
                tx.execute(
                    "UPDATE public.codenexus_v2_contest_teams SET captain_id = $2 WHERE team_id = $1",
                    &[&team_id, &new_captain],
                )?;
            }
            _ => {}
        }
        tx.commit()?;
        Ok(())
    }

    // ── D3: Scoreboard Dynamic Replay ───────────────────────────────────────

    pub fn contest_scoreboard_replay(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
    ) -> Result<ContestScoreboardReplay> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let Some(crow) = tx.query_opt(
            "SELECT starts_at, ends_at, freeze_at, unfrozen, format,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1 AND (
                 spectator_scoreboard
                 OR ($3 AND organizer_id = $2)
                 OR ($4 AND EXISTS (
                     SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                     WHERE contest_id = $1 AND learner_id = $2
                 ))
             )",
            &[
                &contest_id,
                &viewer.id(),
                &(viewer.role() == Role::Teacher),
                &(viewer.role() == Role::Student),
            ],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let starts_at: i64 = crow.get(0);
        let ends_at: i64 = crow.get(1);
        let freeze_at: Option<i64> = crow.get(2);
        let unfrozen: bool = crow.get(3);
        let format: String = crow.get(4);
        let now_ts: i64 = crow.get(5);

        let revealed = (freeze_at.is_none() && format != "OI") || unfrozen;
        if now_ts < ends_at || !revealed {
            return Err(ContestAdvancedError::Conflict("replay_not_available").into());
        }

        let problems: Vec<String> = tx
            .query(
                "SELECT problem_id FROM public.codenexus_v2_contest_problems
                 WHERE contest_id = $1 ORDER BY problem_id COLLATE \"C\"",
                &[&contest_id],
            )?
            .into_iter()
            .map(|r| r.get(0))
            .collect();

        let entrant_rows = tx.query(
            "SELECT entrant_id, display_name, team_id, members
             FROM (
                 SELECT t.team_id AS entrant_id,
                        t.name AS display_name,
                        t.team_id AS team_id,
                        array_agg(m.learner_id ORDER BY m.joined_at ASC, m.learner_id COLLATE \"C\") AS members
                 FROM public.codenexus_v2_contest_teams t
                 JOIN public.codenexus_v2_contest_team_members m ON m.team_id = t.team_id
                 JOIN public.codenexus_v2_active_contest_registrations r
                   ON r.contest_id = m.contest_id AND r.learner_id = m.learner_id
                 WHERE t.contest_id = $1
                 GROUP BY t.team_id, t.name
                 UNION ALL
                 SELECT r.learner_id AS entrant_id,
                        r.learner_id AS display_name,
                        NULL::text AS team_id,
                        ARRAY[]::text[] AS members
                 FROM public.codenexus_v2_active_contest_registrations r
                 WHERE r.contest_id = $1
                   AND NOT EXISTS (
                       SELECT 1 FROM public.codenexus_v2_contest_team_members m
                       WHERE m.contest_id = r.contest_id AND m.learner_id = r.learner_id
                   )
             ) AS entrants
             ORDER BY entrant_id COLLATE \"C\"",
            &[&contest_id],
        )?;
        let mut name_map: BTreeMap<String, String> = BTreeMap::new();
        let mut entrants = Vec::with_capacity(entrant_rows.len());
        for er in entrant_rows {
            let entrant_id: String = er.get(0);
            let display_name: String = er.get(1);
            name_map.insert(entrant_id.clone(), display_name.clone());
            entrants.push(ReplayEntrant {
                entrant_id,
                display_name,
                team_id: er.get(2),
                members: er.get(3),
            });
        }

        let starts_at_us = starts_at.saturating_mul(1_000_000);
        let event_rows = tx.query(
            "SELECT s.id,
                    s.contest_received_at_us,
                    COALESCE(s.team_id, m.team_id, s.learner_id) AS entrant_id,
                    s.problem_id,
                    t.result,
                    t.score_basis_points::integer
             FROM public.codenexus_v2_submissions s
             LEFT JOIN public.codenexus_v2_contest_team_members m
               ON m.contest_id = s.contest_id AND m.learner_id = s.learner_id
             JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.contest_id = $1
               AND s.contest_official
               AND t.result IS NOT NULL
               AND t.result <> '\"system_error\"'::jsonb
             ORDER BY s.contest_received_at_us ASC, s.id COLLATE \"C\" ASC
             LIMIT $2",
            &[&contest_id, &MAX_REPLAY_EVENTS],
        )?;
        let mut events = Vec::with_capacity(event_rows.len());
        for ev in event_rows {
            let received_at_us: i64 = ev.get(1);
            let elapsed_us = (received_at_us - starts_at_us).max(0);
            let elapsed_sec = elapsed_us / 1_000_000;
            let minute = elapsed_sec / 60;
            let entrant_id: String = ev.get(2);
            let entrant_name = name_map
                .get(&entrant_id)
                .cloned()
                .unwrap_or_else(|| entrant_id.clone());
            let result_val: Value = ev.get(4);
            let verdict = result_val.as_str().unwrap_or("unknown").to_owned();
            let score_bp: i32 = ev.get::<_, Option<i32>>(5).unwrap_or(0);
            events.push(ReplayEvent {
                submission_id: ev.get(0),
                elapsed_sec,
                minute,
                entrant_id,
                entrant_name,
                problem_id: ev.get(3),
                verdict,
                score_basis_points: u16::try_from(score_bp.clamp(0, 10_000)).unwrap_or(0),
            });
        }
        tx.commit()?;
        let duration_minutes = ((ends_at - starts_at).max(60) + 59) / 60;
        Ok(ContestScoreboardReplay {
            contest_id: contest_id.to_owned(),
            format,
            starts_at,
            ends_at,
            duration_minutes,
            penalty_minutes: ACM_PENALTY_MINUTES,
            problems,
            entrants,
            events,
        })
    }

    // ── D4: Hack & Post-Contest System Test Rejudge ─────────────────────────

    pub fn list_contest_hacks(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
    ) -> Result<Vec<ContestHackRecord>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let Some(crow) = self.client.query_opt(
            "SELECT organizer_id, ends_at, spectator_scoreboard,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                        WHERE contest_id = $1 AND learner_id = $2
                    ) AS registered, format, unfrozen, freeze_at
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1",
            &[&contest_id, &viewer.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let ends_at: i64 = crow.get(1);
        let spectator: bool = crow.get(2);
        let now_ts: i64 = crow.get(3);
        let registered: bool = crow.get(4);
        let is_organizer = viewer.role() == Role::Teacher && organizer_id == viewer.id();
        if !is_organizer && !registered && !spectator {
            return Err(ContestAdvancedError::NotFound.into());
        }
        check_results_visible(is_organizer, crow.get(5), crow.get(6), crow.get(7), now_ts)?;
        let ended = now_ts >= ends_at;

        let rows = self.client.query(
            "SELECT id, contest_id, problem_id, revision, hacker_id,
                    target_submission_id, target_learner_id, hack_input,
                    status, verdict, detail, appended_to_tests, created_at, judged_at
             FROM public.codenexus_v2_contest_hacks
             WHERE contest_id = $1
             ORDER BY created_at DESC, id DESC
             LIMIT 200",
            &[&contest_id],
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let hacker_id: String = row.get(4);
            let show_input = is_organizer || ended || hacker_id == viewer.id();
            let preview = if show_input {
                let raw: Vec<u8> = row.get(7);
                let text = String::from_utf8_lossy(&raw);
                let snippet: String = text.chars().take(240).collect();
                Some(snippet)
            } else {
                None
            };
            out.push(ContestHackRecord {
                id: row.get(0),
                contest_id: row.get(1),
                problem_id: row.get(2),
                revision: row.get(3),
                hacker_id,
                target_submission_id: row.get(5),
                target_learner_id: row.get(6),
                status: row.get(8),
                verdict: row.get(9),
                detail: row.get(10),
                appended_to_tests: row.get(11),
                hack_input_preview: preview,
                created_at: row.get(12),
                judged_at: row.get(13),
            });
        }
        Ok(out)
    }

    pub fn list_hackable_targets(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
        problem_filter: Option<&str>,
    ) -> Result<Vec<HackableTarget>> {
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || problem_filter.is_some_and(|p| p.contains('\0'))
        {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let Some(crow) = self.client.query_opt(
            "SELECT organizer_id, starts_at, ends_at, format, unfrozen, allow_hacks,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                        WHERE contest_id = $1 AND learner_id = $2
                    ) AS registered, freeze_at
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1",
            &[&contest_id, &viewer.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let starts_at: i64 = crow.get(1);
        let ends_at: i64 = crow.get(2);
        let format: String = crow.get(3);
        let unfrozen: bool = crow.get(4);
        let allow_hacks: bool = crow.get(5);
        let now_ts: i64 = crow.get(6);
        let registered: bool = crow.get(7);
        let is_organizer = viewer.role() == Role::Teacher && organizer_id == viewer.id();
        if !is_organizer && !registered {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        if !allow_hacks {
            return Err(ContestAdvancedError::Conflict("hacks_disabled").into());
        }
        if now_ts < starts_at {
            return Err(ContestAdvancedError::Conflict("contest_not_started").into());
        }
        check_results_visible(is_organizer, &format, unfrozen, crow.get(8), now_ts)?;

        // Determine viewer's team (if any) so they don't target their own team's code.
        let my_team: Option<String> = self
            .client
            .query_opt(
                "SELECT team_id FROM public.codenexus_v2_contest_team_members
                 WHERE contest_id = $1 AND learner_id = $2",
                &[&contest_id, &viewer.id()],
            )?
            .map(|r| r.get(0));

        // During the contest, non-organizers can only inspect/hack problems they (or their team) already solved.
        let solved_problems: Vec<String> = if is_organizer || now_ts >= ends_at {
            self.client
                .query(
                    "SELECT problem_id FROM public.codenexus_v2_contest_problems WHERE contest_id = $1",
                    &[&contest_id],
                )?
                .into_iter()
                .map(|r| r.get(0))
                .collect()
        } else {
            self.client
                .query(
                    "SELECT DISTINCT s.problem_id
                     FROM public.codenexus_v2_submissions s
                     JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                     WHERE s.contest_id = $1 AND s.contest_official
                       AND t.result = '\"accepted\"'::jsonb
                       AND (s.learner_id = $2 OR ($3::text IS NOT NULL AND s.team_id = $3))",
                    &[&contest_id, &viewer.id(), &my_team],
                )?
                .into_iter()
                .map(|r| r.get(0))
                .collect()
        };
        if solved_problems.is_empty() {
            return Ok(Vec::new());
        }

        let rows = self.client.query(
            "SELECT DISTINCT ON (s.problem_id, COALESCE(s.team_id, s.learner_id))
                    s.id, s.problem_id, COALESCE(s.judge_revision, s.revision) AS revision,
                    s.learner_id, s.team_id, s.language, s.received_at, s.source
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.contest_id = $1
               AND s.contest_official
               AND t.result = '\"accepted\"'::jsonb
               AND s.problem_id = ANY($2)
               AND ($3::text IS NULL OR s.problem_id = $3)
               AND ($4 OR (s.learner_id <> $5 AND ($6::text IS NULL OR s.team_id IS DISTINCT FROM $6)))
             ORDER BY s.problem_id, COALESCE(s.team_id, s.learner_id),
                      s.contest_received_at_us DESC, s.id COLLATE \"C\" DESC
             LIMIT 100",
            &[
                &contest_id,
                &solved_problems,
                &problem_filter,
                &is_organizer,
                &viewer.id(),
                &my_team,
            ],
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let source_bytes: Vec<u8> = row.get(7);
            out.push(HackableTarget {
                submission_id: row.get(0),
                problem_id: row.get(1),
                revision: row.get(2),
                learner_id: row.get(3),
                team_id: row.get(4),
                language: row.get(5),
                received_at: row.get(6),
                source: String::from_utf8_lossy(&source_bytes).into_owned(),
            });
        }
        Ok(out)
    }

    pub fn submit_contest_hack(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        target_submission_id: &str,
        hack_input: &str,
    ) -> Result<ContestHackRecord> {
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || target_submission_id.is_empty()
            || target_submission_id.contains('\0')
        {
            return Err(ContestAdvancedError::NotFound.into());
        }
        if hack_input.is_empty()
            || hack_input.len() > MAX_HACK_INPUT_BYTES
            || hack_input.contains('\0')
        {
            return Err(ContestAdvancedError::InvalidInput("invalid_hack_input").into());
        }
        let mut tx = self.client.transaction()?;
        let Some(crow) = tx.query_opt(
            "SELECT organizer_id, starts_at, ends_at, format, unfrozen, allow_hacks,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                        WHERE contest_id = $1 AND learner_id = $2
                    ) AS registered, freeze_at
             FROM public.codenexus_v2_contests
             WHERE contest_id = $1",
            &[&contest_id, &actor.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let starts_at: i64 = crow.get(1);
        let ends_at: i64 = crow.get(2);
        let format: String = crow.get(3);
        let unfrozen: bool = crow.get(4);
        let allow_hacks: bool = crow.get(5);
        let now_ts: i64 = crow.get(6);
        let registered: bool = crow.get(7);
        let is_organizer = actor.role() == Role::Teacher && organizer_id == actor.id();

        if !is_organizer && !registered {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        if !allow_hacks {
            return Err(ContestAdvancedError::Conflict("hacks_disabled").into());
        }
        if now_ts < starts_at {
            return Err(ContestAdvancedError::Conflict("contest_not_started").into());
        }
        check_results_visible(is_organizer, &format, unfrozen, crow.get(8), now_ts)?;

        let Some(srow) = tx.query_opt(
            "SELECT s.problem_id, COALESCE(s.judge_revision, s.revision) AS revision,
                    s.learner_id, s.team_id, t.result
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.id = $1 AND s.contest_id = $2 AND s.contest_official",
            &[&target_submission_id, &contest_id],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let problem_id: String = srow.get(0);
        let revision: String = srow.get(1);
        let target_learner_id: String = srow.get(2);
        let target_team_id: Option<String> = srow.get(3);
        let target_result: Option<Value> = srow.get(4);
        if target_result.as_ref().and_then(Value::as_str) != Some("accepted") {
            return Err(ContestAdvancedError::Conflict("target_not_accepted").into());
        }

        let my_team: Option<String> = tx
            .query_opt(
                "SELECT team_id FROM public.codenexus_v2_contest_team_members
                 WHERE contest_id = $1 AND learner_id = $2",
                &[&contest_id, &actor.id()],
            )?
            .map(|r| r.get(0));
        if !is_organizer
            && (target_learner_id == actor.id() || (my_team.is_some() && my_team == target_team_id))
        {
            return Err(ContestAdvancedError::InvalidInput("cannot_hack_own_submission").into());
        }

        if !is_organizer && now_ts < ends_at {
            let solved: bool = tx
                .query_one(
                    "SELECT EXISTS (
                         SELECT 1
                         FROM public.codenexus_v2_submissions s
                         JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                         WHERE s.contest_id = $1 AND s.problem_id = $2
                           AND s.contest_official AND t.result = '\"accepted\"'::jsonb
                           AND (s.learner_id = $3 OR ($4::text IS NOT NULL AND s.team_id = $4))
                     )",
                    &[&contest_id, &problem_id, &actor.id(), &my_team],
                )?
                .get(0);
            if !solved {
                return Err(ContestAdvancedError::Forbidden.into());
            }
        }

        // Ensure a reference solution exists so the worker can deterministically validate hack input.
        let has_ref: bool = tx
            .query_one(
                "SELECT EXISTS (
                     SELECT 1 FROM public.codenexus_v2_problem_references
                     WHERE problem_id = $1 AND revision = $2
                 )",
                &[&problem_id, &revision],
            )?
            .get(0);
        if !has_ref {
            return Err(ContestAdvancedError::InvalidInput("no_reference_solution").into());
        }

        super::lock_account_writes(&mut tx, actor.id())?;
        let recent = tx.query_one(
            "SELECT count(*) FILTER (WHERE created_at > $3 - 60::bigint),
                    bool_or(status IN ('queued', 'running') AND target_submission_id = $4 AND hack_input = $5)
             FROM public.codenexus_v2_contest_hacks
             WHERE contest_id = $1 AND hacker_id = $2
               AND (created_at > $3 - 60::bigint OR status IN ('queued', 'running'))",
            &[&contest_id, &actor.id(), &now_ts, &target_submission_id, &hack_input.as_bytes()],
        )?;
        if recent.get::<_, Option<bool>>(1) == Some(true) {
            return Err(ContestAdvancedError::Conflict("hack_already_pending").into());
        }
        if recent.get::<_, i64>(0) >= 10 {
            return Err(ContestAdvancedError::Conflict("hack_rate_limited").into());
        }
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_contest_hacks
                 (contest_id, problem_id, revision, hacker_id, target_submission_id,
                  target_learner_id, hack_input, status, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'queued', $8)
             RETURNING id, created_at",
            &[
                &contest_id,
                &problem_id,
                &revision,
                &actor.id(),
                &target_submission_id,
                &target_learner_id,
                &hack_input.as_bytes(),
                &now_ts,
            ],
        )?;
        let hack_id: i64 = row.get(0);
        let created_at: i64 = row.get(1);
        tx.commit()?;
        Ok(ContestHackRecord {
            id: hack_id,
            contest_id: contest_id.to_owned(),
            problem_id,
            revision,
            hacker_id: actor.id().to_owned(),
            target_submission_id: target_submission_id.to_owned(),
            target_learner_id,
            status: "queued".to_owned(),
            verdict: None,
            detail: String::new(),
            appended_to_tests: false,
            hack_input_preview: Some(hack_input.chars().take(240).collect()),
            created_at,
            judged_at: None,
        })
    }

    /// Worker entry point: claim one pending hack job for sandbox execution.
    pub fn claim_hack(&mut self, lease_secs: i32) -> Result<Option<HackClaim>> {
        if lease_secs <= 0 {
            return Err("lease duration must be positive".into());
        }
        let mut tx = self.client.transaction()?;
        let Some(row) = tx.query_opt(
            "WITH next_hack AS (
                 SELECT id FROM public.codenexus_v2_contest_hacks
                 WHERE status = 'queued'
                    OR (status = 'running' AND (lease_until IS NULL OR lease_until <= statement_timestamp()))
                 ORDER BY created_at ASC, id ASC
                 LIMIT 1 FOR UPDATE SKIP LOCKED
             )
             UPDATE public.codenexus_v2_contest_hacks h
             SET status = 'running',
                 lease_until = clock_timestamp() + $1::integer * INTERVAL '1 second'
             FROM next_hack
             WHERE h.id = next_hack.id
             RETURNING h.id, h.contest_id, h.problem_id, h.revision, h.hacker_id,
                       h.target_submission_id, h.target_learner_id, h.hack_input, h.lease_until",
            &[&lease_secs],
        )?
        else {
            tx.commit()?;
            return Ok(None);
        };
        let hack_id: i64 = row.get(0);
        let contest_id: String = row.get(1);
        let problem_id: String = row.get(2);
        let revision: String = row.get(3);
        let hacker_id: String = row.get(4);
        let target_submission_id: String = row.get(5);
        let target_learner_id: String = row.get(6);
        let hack_input_bytes: Vec<u8> = row.get(7);

        let detail_row = tx.query_one(
            "SELECT s.language, s.source, v.time_limit_ms, v.memory_limit_mib, v.checker_source,
                    (SELECT r.reference_solutions
                     FROM public.codenexus_v2_problem_references r
                     WHERE r.problem_id = $2 AND r.revision = $3) AS reference_solutions
             FROM public.codenexus_v2_submissions s
             JOIN public.codenexus_v2_problem_versions v
               ON v.problem_id = $2 AND v.revision = $3
             WHERE s.id = $1",
            &[&target_submission_id, &problem_id, &revision],
        )?;
        let lang_str: String = detail_row.get(0);
        let target_language =
            Language::from_id(&lang_str).ok_or("unknown target submission language")?;
        let target_source = String::from_utf8(detail_row.get::<_, Vec<u8>>(1))?;
        let limits = limits_from_row(&detail_row)?;
        let checker_source: Option<String> = detail_row.get(4);
        let refs_val: Option<Value> = detail_row.get(5);
        let references: Vec<SavedReference> = match refs_val {
            Some(v) => serde_json::from_value(v)?,
            None => Vec::new(),
        };
        tx.commit()?;
        Ok(Some(HackClaim {
            lease_until: row.get(8),
            hack_id,
            contest_id,
            problem_id,
            revision,
            hacker_id,
            target_submission_id,
            target_learner_id,
            target_language,
            target_source,
            hack_input: String::from_utf8_lossy(&hack_input_bytes).into_owned(),
            references,
            checker_source,
            limits,
        }))
    }

    /// Worker entry point: finalize hack verdict; if succeeded, append validated testcase to
    /// contest hack cases, requeue target submission, and notify both participants.
    pub fn finish_hack(
        &mut self,
        claim: &HackClaim,
        status: &str,
        verdict: Option<RunResult>,
        expected_output: Option<&str>,
        detail: &str,
    ) -> Result<()> {
        let mut tx = self.client.transaction()?;
        let now_ts = now_epoch(&mut tx)?;
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_contest_hacks
             WHERE id = $1 AND status = 'running' AND lease_until = $2 FOR UPDATE",
                &[&claim.hack_id, &claim.lease_until],
            )?
            .is_none()
        {
            return Ok(());
        }
        let verdict_str = verdict
            .map(serde_json::to_value)
            .transpose()?
            .and_then(|v| v.as_str().map(str::to_owned));
        let mut appended = false;

        if status == "succeeded" {
            if let Some(expected) = expected_output {
                tx.query_one(
                    "SELECT 1 FROM public.codenexus_v2_contest_problems
                     WHERE contest_id = $1 AND problem_id = $2 AND revision = $3 FOR NO KEY UPDATE",
                    &[&claim.contest_id, &claim.problem_id, &claim.revision],
                )?;
                let next_idx: i32 = tx
                    .query_one(
                        "SELECT COALESCE(MAX(case_index) + 1, 0)
                         FROM public.codenexus_v2_contest_hack_cases
                         WHERE contest_id = $1 AND problem_id = $2 AND revision = $3",
                        &[&claim.contest_id, &claim.problem_id, &claim.revision],
                    )?
                    .get(0);
                let payload = serde_json::to_value(TestCase {
                    input: claim.hack_input.clone(),
                    expected: expected.to_owned(),
                })?;
                let inserted = tx.execute(
                    "INSERT INTO public.codenexus_v2_contest_hack_cases
                         (contest_id, problem_id, revision, hack_id, case_index, payload, created_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)
                     ON CONFLICT (hack_id) DO NOTHING",
                    &[
                        &claim.contest_id,
                        &claim.problem_id,
                        &claim.revision,
                        &claim.hack_id,
                        &next_idx,
                        &payload,
                        &now_ts,
                    ],
                )?;
                appended = inserted > 0;
                // Requeue the hacked submission immediately so it reflects the new hack case.
                let _ = requeue_submission_tx(&mut tx, &claim.target_submission_id)?;
            }
        }

        let expected_bytes = expected_output.map(str::as_bytes);
        tx.execute(
            "UPDATE public.codenexus_v2_contest_hacks
             SET status = $2,
                 verdict = $3,
                 expected_output = $4,
                 detail = $5,
                 appended_to_tests = $6,
                 lease_until = NULL,
                 judged_at = $7
             WHERE id = $1",
            &[
                &claim.hack_id,
                &status,
                &verdict_str,
                &expected_bytes,
                &detail,
                &appended,
                &now_ts,
            ],
        )?;

        if status == "succeeded" {
            let _ = push_notification_tx(
                &mut tx,
                &claim.hacker_id,
                "contest_hack",
                &format!("Hack 成功：{}", claim.problem_id),
                &format!(
                    "你在竞赛 {} 中针对提交 {} 的反例验证成功，已自动加入补测集。",
                    claim.contest_id, claim.target_submission_id
                ),
                &format!("#view=contest-room&contest={}&ctab=hacks", claim.contest_id),
            );
            if claim.target_learner_id != claim.hacker_id {
                let _ = push_notification_tx(
                    &mut tx,
                    &claim.target_learner_id,
                    "contest_hack",
                    &format!("提交被 Hack：{}", claim.problem_id),
                    &format!(
                        "你在竞赛 {} 的提交 {} 未通过反例校验，系统已触发重判。",
                        claim.contest_id, claim.target_submission_id
                    ),
                    &format!("#view=contest-room&contest={}&ctab=hacks", claim.contest_id),
                );
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Organizer one-click System Test / Contest Rejudge (re-runs official submissions
    /// against base cases plus all appended hack cases).
    pub fn rejudge_contest_submissions(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        problem_id: Option<&str>,
        submission_id: Option<&str>,
    ) -> Result<ContestRejudgeResult> {
        if actor.role() != Role::Teacher {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || problem_id.is_some_and(|p| p.contains('\0'))
            || submission_id.is_some_and(|s| s.contains('\0'))
        {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let mut tx = self.client.transaction()?;
        let Some(organizer_id) = tx
            .query_opt(
                "SELECT organizer_id FROM public.codenexus_v2_contests WHERE contest_id = $1 FOR SHARE",
                &[&contest_id],
            )?
            .map(|r| r.get::<_, String>(0))
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        if organizer_id != actor.id() {
            return Err(ContestAdvancedError::NotFound.into());
        }

        let target_ids: Vec<String> = tx
            .query(
                "SELECT id FROM public.codenexus_v2_submissions
                 WHERE contest_id = $1
                   AND contest_official
                   AND ($2::text IS NULL OR problem_id = $2)
                   AND ($3::text IS NULL OR id = $3)
                 ORDER BY id COLLATE \"C\"",
                &[&contest_id, &problem_id, &submission_id],
            )?
            .into_iter()
            .map(|r| r.get(0))
            .collect();

        let mut requeued = 0usize;
        for sid in &target_ids {
            if requeue_submission_tx(&mut tx, sid)? {
                requeued += 1;
            }
        }
        let hack_cases_active: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_contest_hack_cases
                 WHERE contest_id = $1 AND ($2::text IS NULL OR problem_id = $2)",
                &[&contest_id, &problem_id],
            )?
            .get(0);
        tx.execute(
            "UPDATE public.codenexus_v2_contests
             SET standings_revision = standings_revision + 1
             WHERE contest_id = $1",
            &[&contest_id],
        )?;
        tx.commit()?;
        Ok(ContestRejudgeResult {
            contest_id: contest_id.to_owned(),
            requeued,
            hack_cases_active: usize::try_from(hack_cases_active).unwrap_or(0),
        })
    }

    // ── D5: Contest Grade Appeals & Arbitration ─────────────────────────────

    pub fn list_contest_appeals(
        &mut self,
        viewer: &Principal,
        contest_id: &str,
    ) -> Result<Vec<ContestAppealRecord>> {
        if contest_id.is_empty() || contest_id.contains('\0') {
            return Err(ContestAdvancedError::NotFound.into());
        }
        let Some(crow) = self.client.query_opt(
            "SELECT organizer_id,
                    EXISTS (
                        SELECT 1 FROM public.codenexus_v2_active_contest_registrations
                        WHERE contest_id = $1 AND learner_id = $2
                    ) AS registered, format, unfrozen, freeze_at,
                    floor(extract(epoch FROM statement_timestamp()))::bigint, ends_at
             FROM public.codenexus_v2_contests WHERE contest_id = $1",
            &[&contest_id, &viewer.id()],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let registered: bool = crow.get(1);
        let is_organizer = viewer.role() == Role::Teacher && organizer_id == viewer.id();
        if !is_organizer && !registered {
            return Err(ContestAdvancedError::Forbidden.into());
        }

        let now_ts: i64 = crow.get(5);
        if !is_organizer && now_ts < crow.get::<_, i64>(6) {
            return Ok(Vec::new());
        }
        check_results_visible(is_organizer, crow.get(2), crow.get(3), crow.get(4), now_ts)?;
        let my_team: Option<String> = if is_organizer {
            None
        } else {
            self.client
                .query_opt(
                    "SELECT team_id FROM public.codenexus_v2_contest_team_members
                     WHERE contest_id = $1 AND learner_id = $2",
                    &[&contest_id, &viewer.id()],
                )?
                .map(|r| r.get(0))
        };

        let rows = self.client.query(
            "SELECT a.id, a.contest_id, a.submission_id, s.problem_id, s.revision, s.language,
                    t.result, t.score_basis_points::integer, s.source,
                    a.appellant_id, a.reason, a.status, a.ruling_note, a.judge_id,
                    a.rejudge_triggered, a.created_at, a.resolved_at
             FROM public.codenexus_v2_contest_appeals a
             JOIN public.codenexus_v2_submissions s ON s.id = a.submission_id
             LEFT JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE a.contest_id = $1 AND s.contest_id = a.contest_id AND s.contest_official
               AND ($2 OR a.appellant_id = $3 OR ($4::text IS NOT NULL AND s.team_id = $4))
             ORDER BY (a.status = 'open') DESC, a.created_at DESC, a.id DESC
             LIMIT 200",
            &[&contest_id, &is_organizer, &viewer.id(), &my_team],
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let res_val: Option<Value> = row.get(6);
            let submission_result = res_val.as_ref().and_then(Value::as_str).map(str::to_owned);
            let bp: Option<i32> = row.get(7);
            let source_bytes: Vec<u8> = row.get(8);
            out.push(ContestAppealRecord {
                id: row.get(0),
                contest_id: row.get(1),
                submission_id: row.get(2),
                problem_id: row.get(3),
                revision: row.get(4),
                language: row.get(5),
                submission_result,
                score_basis_points: bp.and_then(|v| u16::try_from(v).ok()),
                submission_source: Some(String::from_utf8_lossy(&source_bytes).into_owned()),
                appellant_id: row.get(9),
                reason: row.get(10),
                status: row.get(11),
                ruling_note: row.get(12),
                judge_id: row.get(13),
                rejudge_triggered: row.get(14),
                created_at: row.get(15),
                resolved_at: row.get(16),
            });
        }
        Ok(out)
    }

    pub fn create_contest_appeal(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        submission_id: &str,
        reason: &str,
    ) -> Result<ContestAppealRecord> {
        if actor.role() != Role::Student {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        let reason = reason.trim();
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || submission_id.is_empty()
            || submission_id.contains('\0')
            || !valid_text(reason, MAX_APPEAL_REASON_CHARS, false)
        {
            return Err(ContestAdvancedError::InvalidInput("invalid_appeal_input").into());
        }
        let mut tx = self.client.transaction()?;
        let Some(crow) = tx.query_opt(
            "SELECT organizer_id, ends_at,
                    floor(extract(epoch FROM statement_timestamp()))::bigint AS now_ts,
                    format, unfrozen, freeze_at
             FROM public.codenexus_v2_contests WHERE contest_id = $1 FOR SHARE",
            &[&contest_id],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let organizer_id: String = crow.get(0);
        let ends_at: i64 = crow.get(1);
        let now_ts: i64 = crow.get(2);
        if now_ts < ends_at {
            return Err(ContestAdvancedError::Conflict("contest_not_ended").into());
        }

        check_results_visible(false, crow.get(3), crow.get(4), crow.get(5), now_ts)?;
        let my_team: Option<String> = tx
            .query_opt(
                "SELECT team_id FROM public.codenexus_v2_contest_team_members
                 WHERE contest_id = $1 AND learner_id = $2",
                &[&contest_id, &actor.id()],
            )?
            .map(|r| r.get(0));
        let Some(srow) = tx.query_opt(
            "SELECT s.problem_id, s.revision, s.language, s.source, t.result, t.score_basis_points::integer
             FROM public.codenexus_v2_submissions s
             LEFT JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.id = $1 AND s.contest_id = $2 AND s.contest_official
               AND (s.learner_id = $3 OR ($4::text IS NOT NULL AND s.team_id = $4)) FOR NO KEY UPDATE OF s",
            &[&submission_id, &contest_id, &actor.id(), &my_team],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };

        let row = tx.query_opt(
            "INSERT INTO public.codenexus_v2_contest_appeals
                 (contest_id, submission_id, appellant_id, reason, status, created_at)
             SELECT $1, $2, $3, $4, 'open', $5
             WHERE NOT EXISTS (
                 SELECT 1 FROM public.codenexus_v2_contest_appeals
                 WHERE contest_id = $1 AND submission_id = $2 AND status = 'open'
             ) ON CONFLICT DO NOTHING
             RETURNING id",
            &[&contest_id, &submission_id, &actor.id(), &reason, &now_ts],
        )?;
        let row = row.ok_or(ContestAdvancedError::Conflict("appeal_already_open"))?;
        let appeal_id: i64 = row.get(0);
        let _ = push_notification_tx(
            &mut tx,
            &organizer_id,
            "contest_appeal",
            &format!("竞赛 {} 收到新成绩申诉", contest_id),
            &format!(
                "选手 {} 对提交 {} 发起仲裁申诉。",
                actor.id(),
                submission_id
            ),
            &format!("#view=contest-room&contest={contest_id}&ctab=appeals"),
        );
        tx.commit()?;

        let res_val: Option<Value> = srow.get(4);
        let bp: Option<i32> = srow.get(5);
        let source_bytes: Vec<u8> = srow.get(3);
        Ok(ContestAppealRecord {
            id: appeal_id,
            contest_id: contest_id.to_owned(),
            submission_id: submission_id.to_owned(),
            problem_id: srow.get(0),
            revision: srow.get(1),
            language: srow.get(2),
            submission_result: res_val.as_ref().and_then(Value::as_str).map(str::to_owned),
            score_basis_points: bp.and_then(|v| u16::try_from(v).ok()),
            submission_source: Some(String::from_utf8_lossy(&source_bytes).into_owned()),
            appellant_id: actor.id().to_owned(),
            reason: reason.to_owned(),
            status: "open".to_owned(),
            ruling_note: String::new(),
            judge_id: None,
            rejudge_triggered: false,
            created_at: now_ts,
            resolved_at: None,
        })
    }

    pub fn resolve_contest_appeal(
        &mut self,
        actor: &Principal,
        contest_id: &str,
        appeal_id: i64,
        decision: &str,
        ruling_note: &str,
        trigger_rejudge: bool,
    ) -> Result<ContestAppealRecord> {
        if actor.role() != Role::Teacher {
            return Err(ContestAdvancedError::Forbidden.into());
        }
        let ruling_note = ruling_note.trim();
        if contest_id.is_empty()
            || contest_id.contains('\0')
            || appeal_id <= 0
            || !matches!(decision, "upheld" | "rejected" | "rejudged")
            || !valid_text(ruling_note, MAX_RULING_NOTE_CHARS, false)
        {
            return Err(ContestAdvancedError::InvalidInput("invalid_appeal_resolution").into());
        }
        let mut tx = self.client.transaction()?;
        let Some(organizer_id) = tx
            .query_opt(
                "SELECT organizer_id FROM public.codenexus_v2_contests WHERE contest_id = $1 FOR SHARE",
                &[&contest_id],
            )?
            .map(|r| r.get::<_, String>(0))
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        if organizer_id != actor.id() {
            return Err(ContestAdvancedError::NotFound.into());
        }

        let Some(arow) = tx.query_opt(
            "SELECT status, submission_id, appellant_id, reason, created_at
             FROM public.codenexus_v2_contest_appeals
             WHERE id = $1 AND contest_id = $2
             FOR UPDATE",
            &[&appeal_id, &contest_id],
        )?
        else {
            return Err(ContestAdvancedError::NotFound.into());
        };
        let current_status: String = arow.get(0);
        if current_status != "open" {
            return Err(ContestAdvancedError::InvalidInput("appeal_already_resolved").into());
        }
        let submission_id: String = arow.get(1);
        let appellant_id: String = arow.get(2);
        let reason: String = arow.get(3);
        let created_at: i64 = arow.get(4);
        let now_ts = now_epoch(&mut tx)?;

        let should_rejudge = trigger_rejudge || decision == "rejudged";
        let mut rejudge_triggered = false;
        if should_rejudge {
            rejudge_triggered = requeue_submission_tx(&mut tx, &submission_id)?;
            if rejudge_triggered {
                tx.execute(
                    "UPDATE public.codenexus_v2_contests
                     SET standings_revision = standings_revision + 1
                     WHERE contest_id = $1",
                    &[&contest_id],
                )?;
            }
        }

        tx.execute(
            "UPDATE public.codenexus_v2_contest_appeals
             SET status = $3,
                 ruling_note = $4,
                 judge_id = $5,
                 rejudge_triggered = $6,
                 resolved_at = $7
             WHERE id = $1 AND contest_id = $2",
            &[
                &appeal_id,
                &contest_id,
                &decision,
                &ruling_note,
                &actor.id(),
                &rejudge_triggered,
                &now_ts,
            ],
        )?;

        let decision_label = match decision {
            "upheld" => "支持申诉",
            "rejudged" => "已触发重判",
            _ => "驳回申诉",
        };
        let _ = push_notification_tx(
            &mut tx,
            &appellant_id,
            "contest_appeal",
            &format!("竞赛申诉仲裁结果：{decision_label}"),
            &format!("竞赛 {contest_id} 裁判说明：{ruling_note}"),
            &format!("#view=contest-room&contest={contest_id}&ctab=appeals"),
        );

        let srow = tx.query_one(
            "SELECT s.problem_id, s.revision, s.language, s.source, t.result, t.score_basis_points::integer
             FROM public.codenexus_v2_submissions s
             LEFT JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
             WHERE s.id = $1",
            &[&submission_id],
        )?;
        tx.commit()?;

        let res_val: Option<Value> = srow.get(4);
        let bp: Option<i32> = srow.get(5);
        let source_bytes: Vec<u8> = srow.get(3);
        Ok(ContestAppealRecord {
            id: appeal_id,
            contest_id: contest_id.to_owned(),
            submission_id,
            problem_id: srow.get(0),
            revision: srow.get(1),
            language: srow.get(2),
            submission_result: res_val.as_ref().and_then(Value::as_str).map(str::to_owned),
            score_basis_points: bp.and_then(|v| u16::try_from(v).ok()),
            submission_source: Some(String::from_utf8_lossy(&source_bytes).into_owned()),
            appellant_id,
            reason,
            status: decision.to_owned(),
            ruling_note: ruling_note.to_owned(),
            judge_id: Some(actor.id().to_owned()),
            rejudge_triggered,
            created_at,
            resolved_at: Some(now_ts),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_text_bounds_and_nul_bytes() {
        assert!(valid_text("Alpha Squad", MAX_TEAM_NAME_CHARS, false));
        assert!(!valid_text("   ", MAX_TEAM_NAME_CHARS, false));
        assert!(!valid_text("bad\0name", MAX_TEAM_NAME_CHARS, false));
        assert!(!valid_text(
            &"a".repeat(MAX_TEAM_NAME_CHARS + 1),
            MAX_TEAM_NAME_CHARS,
            false
        ));
        assert!(valid_text("", MAX_RULING_NOTE_CHARS, true));
    }

    #[test]
    fn error_display_codes_are_stable() {
        assert_eq!(ContestAdvancedError::Forbidden.to_string(), "forbidden");
        assert_eq!(ContestAdvancedError::NotFound.to_string(), "not_found");
        assert_eq!(
            ContestAdvancedError::Conflict("team_roster_locked").to_string(),
            "team_roster_locked"
        );
        assert_eq!(
            ContestAdvancedError::InvalidInput("appeal_already_resolved").to_string(),
            "appeal_already_resolved"
        );
    }
}
