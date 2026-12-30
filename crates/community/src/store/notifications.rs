use codenexus_core::{identity::Principal, runtime::Result};

use super::{
    drain_notification_outbox_tx, CollaborationError, CommunityStore, NotificationItem,
    NotificationsResponse,
};

impl CommunityStore {
    pub fn list_notifications(
        &mut self,
        actor: &Principal,
        unread_only: bool,
        limit: i64,
    ) -> Result<NotificationsResponse> {
        let clamped = limit.clamp(1, 100);
        drain_notification_outbox_tx(&mut self.client, actor.id())?;
        let unread_count_i64: i64 = self
            .client
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_notifications
                 WHERE recipient_id = $1 AND read_at IS NULL",
                &[&actor.id()],
            )?
            .get(0);
        let rows = self.client.query(
            "SELECT id, kind, title, body, link_hash, read_at, created_at
             FROM public.codenexus_v2_notifications
             WHERE recipient_id = $1 AND ($2::boolean = false OR read_at IS NULL)
             ORDER BY (read_at IS NOT NULL) ASC, created_at DESC, id DESC
             LIMIT $3",
            &[&actor.id(), &unread_only, &clamped],
        )?;
        let notifications = rows
            .into_iter()
            .map(|r| NotificationItem {
                id: r.get(0),
                kind: r.get(1),
                title: r.get(2),
                body: r.get(3),
                link_hash: r.get(4),
                read_at: r.get(5),
                created_at: r.get(6),
            })
            .collect();
        Ok(NotificationsResponse {
            unread_count: usize::try_from(unread_count_i64.max(0)).unwrap_or(0),
            notifications,
        })
    }

    pub fn mark_notifications_read(
        &mut self,
        actor: &Principal,
        ids: Option<&[i64]>,
        mark_all: bool,
    ) -> Result<usize> {
        drain_notification_outbox_tx(&mut self.client, actor.id())?;
        if mark_all {
            self.client.execute(
                "UPDATE public.codenexus_v2_notifications
                 SET read_at = floor(extract(epoch FROM statement_timestamp()))::bigint
                 WHERE recipient_id = $1 AND read_at IS NULL",
                &[&actor.id()],
            )?;
        } else if let Some(list) = ids {
            if list.len() > 200 {
                return Err(CollaborationError::InvalidInput("invalid_notification_ids").into());
            }
            if !list.is_empty() {
                self.client.execute(
                    "UPDATE public.codenexus_v2_notifications
                     SET read_at = floor(extract(epoch FROM statement_timestamp()))::bigint
                     WHERE recipient_id = $1 AND id = ANY($2) AND read_at IS NULL",
                    &[&actor.id(), &list],
                )?;
            }
        }
        let unread_count_i64: i64 = self
            .client
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_notifications
                 WHERE recipient_id = $1 AND read_at IS NULL",
                &[&actor.id()],
            )?
            .get(0);
        Ok(usize::try_from(unread_count_i64.max(0)).unwrap_or(0))
    }
}
