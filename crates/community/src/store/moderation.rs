use codenexus_core::{
    identity::{Principal, Role},
    runtime::Result,
};

use super::{
    push_notification_tx, valid_text, CollaborationError, CommunityStore, ContentReportRecord,
    MAX_MODERATION_NOTE_CHARS, MAX_REPORT_REASON_CHARS,
};

impl CommunityStore {
    pub fn create_content_report(
        &mut self,
        actor: &Principal,
        target_kind: &str,
        target_id: i64,
        reason: &str,
    ) -> Result<ContentReportRecord> {
        let reason = reason.trim();
        if target_kind != "discussion"
            || target_id <= 0
            || !valid_text(reason, MAX_REPORT_REASON_CHARS, false)
        {
            return Err(CollaborationError::InvalidInput("invalid_report").into());
        }
        let mut tx = self.client.transaction()?;
        let post = tx.query_opt(
            "SELECT d.problem_id, d.author_id, d.title, d.body
             FROM public.codenexus_v2_problem_discussions d
             JOIN public.codenexus_v2_community_proj_visible_catalog c ON c.problem_id = d.problem_id
             WHERE d.id = $1 AND d.hidden_at IS NULL",
            &[&target_id],
        )?;
        let Some(p_row) = post else {
            return Err(CollaborationError::NotFound.into());
        };
        let row = tx.query_opt(
            "INSERT INTO public.codenexus_v2_content_reports
                 (target_kind, target_id, reporter_id, reason, status)
             VALUES ($1, $2, $3, $4, 'open')
             ON CONFLICT (target_kind, target_id, reporter_id) WHERE status = 'open'
             DO NOTHING
             RETURNING id, target_kind, target_id, reporter_id, reason, status,
                       handled_by, action_taken, created_at, resolved_at",
            &[&target_kind, &target_id, &actor.id(), &reason],
        )?;
        let Some(r) = row else {
            return Err(CollaborationError::Conflict("report_already_open").into());
        };
        tx.commit()?;
        Ok(ContentReportRecord {
            id: r.get(0),
            target_kind: r.get(1),
            target_id: r.get(2),
            reporter_id: r.get(3),
            reason: r.get(4),
            status: r.get(5),
            handled_by: r.get(6),
            action_taken: r.get(7),
            created_at: r.get(8),
            resolved_at: r.get(9),
            target_problem_id: Some(p_row.get(0)),
            target_author_id: Some(p_row.get(1)),
            target_title: Some(p_row.get(2)),
            target_body: Some(p_row.get(3)),
        })
    }

    pub fn list_content_reports(
        &mut self,
        actor: &Principal,
        status_filter: Option<&str>,
    ) -> Result<Vec<ContentReportRecord>> {
        if actor.role() != Role::Teacher {
            return Err(CollaborationError::Forbidden.into());
        }
        let filter = status_filter.unwrap_or("open").trim().to_ascii_lowercase();
        if !matches!(filter.as_str(), "open" | "all" | "hidden" | "dismissed") {
            return Err(CollaborationError::InvalidInput("invalid_report_filter").into());
        }
        let rows = self.client.query(
            "SELECT r.id, r.target_kind, r.target_id, r.reporter_id, r.reason, r.status,
                    r.handled_by, r.action_taken, r.created_at, r.resolved_at,
                    d.problem_id, d.author_id, d.title, d.body
             FROM public.codenexus_v2_content_reports r
             LEFT JOIN public.codenexus_v2_problem_discussions d
               ON r.target_kind = 'discussion' AND d.id = r.target_id
             WHERE ($1 = 'all' OR r.status = $1)
             ORDER BY (r.status = 'open') DESC, r.created_at DESC, r.id DESC
             LIMIT 100",
            &[&filter],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| ContentReportRecord {
                id: r.get(0),
                target_kind: r.get(1),
                target_id: r.get(2),
                reporter_id: r.get(3),
                reason: r.get(4),
                status: r.get(5),
                handled_by: r.get(6),
                action_taken: r.get(7),
                created_at: r.get(8),
                resolved_at: r.get(9),
                target_problem_id: r.get(10),
                target_author_id: r.get(11),
                target_title: r.get(12),
                target_body: r.get(13),
            })
            .collect())
    }

    pub fn resolve_content_report(
        &mut self,
        moderator: &Principal,
        report_id: i64,
        action: &str,
        note: &str,
    ) -> Result<ContentReportRecord> {
        if moderator.role() != Role::Teacher {
            return Err(CollaborationError::Forbidden.into());
        }
        let act = action.trim().to_ascii_lowercase();
        let note = note.trim();
        if report_id <= 0
            || !matches!(act.as_str(), "hide" | "dismiss")
            || !valid_text(note, MAX_MODERATION_NOTE_CHARS, true)
        {
            return Err(CollaborationError::InvalidInput("invalid_moderation_action").into());
        }
        let next_status = if act == "hide" { "hidden" } else { "dismissed" };
        let mut tx = self.client.transaction()?;
        let existing = tx.query_opt(
            "SELECT status, target_kind, target_id, reporter_id
             FROM public.codenexus_v2_content_reports
             WHERE id = $1 FOR UPDATE",
            &[&report_id],
        )?;
        let Some(ex) = existing else {
            return Err(CollaborationError::NotFound.into());
        };
        let cur_status: String = ex.get(0);
        if cur_status != "open" {
            return Err(CollaborationError::InvalidInput("report_already_resolved").into());
        }
        let target_kind: String = ex.get(1);
        let target_id: i64 = ex.get(2);
        let reporter_id: String = ex.get(3);

        if act == "hide" && target_kind == "discussion" {
            tx.execute(
                "UPDATE public.codenexus_v2_problem_discussions
                 SET hidden_at = COALESCE(hidden_at, floor(extract(epoch FROM statement_timestamp()))::bigint),
                     hidden_by = COALESCE(hidden_by, $2)
                 WHERE id = $1",
                &[&target_id, &moderator.id()],
            )?;
            tx.execute(
                "UPDATE public.codenexus_v2_content_reports
                 SET status = 'hidden',
                     handled_by = $3,
                     action_taken = $4,
                     resolved_at = floor(extract(epoch FROM statement_timestamp()))::bigint
                 WHERE target_kind = 'discussion' AND target_id = $1 AND id <> $2 AND status = 'open'",
                &[&target_id, &report_id, &moderator.id(), &note],
            )?;
        }

        let row = tx.query_one(
            "UPDATE public.codenexus_v2_content_reports
             SET status = $2,
                 handled_by = $3,
                 action_taken = $4,
                 resolved_at = floor(extract(epoch FROM statement_timestamp()))::bigint
             WHERE id = $1 AND status = 'open'
             RETURNING id, target_kind, target_id, reporter_id, reason, status,
                       handled_by, action_taken, created_at, resolved_at",
            &[&report_id, &next_status, &moderator.id(), &note],
        )?;
        let preview = tx.query_opt(
            "SELECT problem_id, author_id, title, body
             FROM public.codenexus_v2_problem_discussions WHERE id = $1",
            &[&target_id],
        )?;
        let notif_title = if act == "hide" {
            "你举报的讨论已隐藏处理"
        } else {
            "你提交的内容举报已复核"
        };
        push_notification_tx(
            &mut tx,
            &reporter_id,
            "moderation",
            notif_title,
            note,
            "#view=community&tab=notifications",
        )?;
        tx.commit()?;
        Ok(ContentReportRecord {
            id: row.get(0),
            target_kind: row.get(1),
            target_id: row.get(2),
            reporter_id: row.get(3),
            reason: row.get(4),
            status: row.get(5),
            handled_by: row.get(6),
            action_taken: row.get(7),
            created_at: row.get(8),
            resolved_at: row.get(9),
            target_problem_id: preview.as_ref().map(|p| p.get(0)),
            target_author_id: preview.as_ref().map(|p| p.get(1)),
            target_title: preview.as_ref().map(|p| p.get(2)),
            target_body: preview.as_ref().map(|p| p.get(3)),
        })
    }
}
