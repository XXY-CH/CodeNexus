use crate::identity::Role;
use crate::runtime::store::outbox::{enqueue_notification_tx, generate_random_code};

use super::*;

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
            let _ = enqueue_notification_tx(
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
}
