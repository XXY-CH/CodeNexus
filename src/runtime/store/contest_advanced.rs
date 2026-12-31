//! Phase D (D1–D5): Team contests, OI post-contest reveal support, scoreboard replay,
//! hack & post-contest system test rejudge, and contest grade appeals & arbitration.

use std::collections::BTreeMap;

use postgres::GenericClient;
use serde::{Deserialize, Serialize};

use super::catalog::problem_similarity::SavedReference;
use super::{Result, Store};
use crate::ide::Language;
use crate::identity::Principal;
use crate::runtime::runner::ExecutionLimits;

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
    pub io_filename: Option<String>,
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

fn requeue_submission_tx(
    client: &mut postgres::Transaction<'_>,
    submission_id: &str,
) -> Result<bool> {
    let Some(row) = client.query_opt(
        "SELECT language FROM public.codenexus_v2_submissions WHERE id = $1",
        &[&submission_id],
    )?
    else {
        return Ok(false);
    };
    let language = Language::from_id(row.get(0)).ok_or("unknown submission language")?;
    let (lock_sql, reset_sql) = super::operations::rejudge_sql(language);
    let Some(task) = client.query_opt(lock_sql, &[&submission_id])? else {
        return Ok(false);
    };
    super::operations::reset_locked_task(client, reset_sql, submission_id, &task)?;
    Ok(true)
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

mod appeals;
mod hacks;
mod replay;
mod teams;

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
