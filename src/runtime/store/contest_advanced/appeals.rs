use crate::identity::Role;
use crate::runtime::store::outbox::enqueue_notification_tx;
use serde_json::Value;

use super::*;

impl Store {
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
        let _ = enqueue_notification_tx(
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
        let _ = enqueue_notification_tx(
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
