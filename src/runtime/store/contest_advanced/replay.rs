use crate::identity::Role;
use crate::runtime::store::contest::ACM_PENALTY_MINUTES;
use postgres::IsolationLevel;
use serde_json::Value;
use std::collections::BTreeMap;

use super::*;

impl Store {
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
}
