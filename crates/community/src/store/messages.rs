use codenexus_core::{identity::Principal, runtime::Result};

use super::{
    push_notification_tx, valid_text, CollaborationError, CommunityStore, DirectMessage,
    DirectMessagesResponse, MessagePeerSummary, MAX_DM_BODY_CHARS, MAX_DM_PER_MINUTE,
};

impl CommunityStore {
    pub fn list_direct_messages(
        &mut self,
        actor: &Principal,
        peer_id: Option<&str>,
        limit: i64,
    ) -> Result<DirectMessagesResponse> {
        let clamped = limit.clamp(1, 100);
        let me = actor.id();

        let unread_i64: i64 = self
            .client
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_direct_messages
                 WHERE recipient_id = $1 AND read_at IS NULL",
                &[&me],
            )?
            .get(0);

        let peer_rows = self.client.query(
            "WITH conv AS (
                 SELECT CASE WHEN sender_id = $1 THEN recipient_id ELSE sender_id END AS peer_id,
                        body, created_at, id,
                        (recipient_id = $1 AND read_at IS NULL) AS is_unread
                 FROM public.codenexus_v2_direct_messages
                 WHERE sender_id = $1 OR recipient_id = $1
             ),
             agg AS (
                 SELECT peer_id,
                        max(created_at) AS last_at,
                        count(*) FILTER (WHERE is_unread)::bigint AS unread_cnt,
                        (array_agg(body ORDER BY created_at DESC, id DESC))[1] AS last_body
                 FROM conv
                 GROUP BY peer_id
             )
             SELECT a.peer_id,
                    COALESCE(NULLIF(rn.display_name, ''), a.peer_id) AS display_name,
                    a.last_body, a.last_at, a.unread_cnt
             FROM agg a
             LEFT JOIN public.codenexus_v2_community_proj_ranking_names rn ON rn.account_id = a.peer_id
             ORDER BY a.last_at DESC, a.peer_id ASC
             LIMIT 50",
            &[&me],
        )?;
        let peers: Vec<MessagePeerSummary> = peer_rows
            .into_iter()
            .map(|r| MessagePeerSummary {
                peer_id: r.get(0),
                display_name: r.get(1),
                last_message: r.get(2),
                last_at: r.get(3),
                unread_count: usize::try_from(r.get::<_, i64>(4).max(0)).unwrap_or(0),
            })
            .collect();

        let messages = if let Some(peer) = peer_id.map(str::trim).filter(|s| !s.is_empty()) {
            if peer.contains('\0') || peer.len() > 256 {
                return Err(CollaborationError::InvalidInput("invalid_peer_id").into());
            }
            let rows = self.client.query(
                "SELECT id, sender_id, recipient_id, body, read_at, created_at
                 FROM public.codenexus_v2_direct_messages
                 WHERE (sender_id = $1 AND recipient_id = $2)
                    OR (sender_id = $2 AND recipient_id = $1)
                 ORDER BY created_at DESC, id DESC
                 LIMIT $3",
                &[&me, &peer, &clamped],
            )?;
            let mut list: Vec<DirectMessage> = rows
                .into_iter()
                .map(|r| DirectMessage {
                    id: r.get(0),
                    sender_id: r.get(1),
                    recipient_id: r.get(2),
                    body: r.get(3),
                    read_at: r.get(4),
                    created_at: r.get(5),
                })
                .collect();
            list.reverse();
            list
        } else {
            Vec::new()
        };

        Ok(DirectMessagesResponse {
            unread_messages: usize::try_from(unread_i64.max(0)).unwrap_or(0),
            peers,
            messages,
        })
    }

    pub fn send_direct_message(
        &mut self,
        actor: &Principal,
        recipient_id: &str,
        body: &str,
    ) -> Result<DirectMessage> {
        let recipient = recipient_id.trim();
        let trimmed_body = body.trim();
        if recipient.is_empty()
            || recipient.len() > 256
            || recipient.contains('\0')
            || recipient == actor.id()
            || !valid_text(trimmed_body, MAX_DM_BODY_CHARS, false)
        {
            return Err(CollaborationError::InvalidInput("invalid_direct_message").into());
        }
        let mut tx = self.client.transaction()?;
        let target_ok = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_community_proj_accounts WHERE id = $1 AND enabled = true",
                &[&recipient],
            )?
            .is_some();
        if !target_ok {
            return Err(CollaborationError::NotFound.into());
        }
        let recent_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_direct_messages
                 WHERE sender_id = $1
                   AND created_at >= floor(extract(epoch FROM statement_timestamp()))::bigint - 60",
                &[&actor.id()],
            )?
            .get(0);
        if recent_count >= MAX_DM_PER_MINUTE {
            return Err(CollaborationError::RateLimited.into());
        }
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_direct_messages (sender_id, recipient_id, body)
             VALUES ($1, $2, $3)
             RETURNING id, sender_id, recipient_id, body, read_at, created_at",
            &[&actor.id(), &recipient, &trimmed_body],
        )?;
        let title = format!("收到来自 {} 的私信", actor.id());
        let link = format!("#view=community&tab=messages&peer={}", actor.id());
        push_notification_tx(
            &mut tx,
            recipient,
            "direct_message",
            &title,
            trimmed_body,
            &link,
        )?;
        tx.commit()?;
        Ok(DirectMessage {
            id: row.get(0),
            sender_id: row.get(1),
            recipient_id: row.get(2),
            body: row.get(3),
            read_at: row.get(4),
            created_at: row.get(5),
        })
    }

    pub fn mark_direct_messages_read(&mut self, actor: &Principal, peer_id: &str) -> Result<()> {
        let peer = peer_id.trim();
        if peer.is_empty() || peer.len() > 256 || peer.contains('\0') {
            return Err(CollaborationError::InvalidInput("invalid_peer_id").into());
        }
        self.client.execute(
            "UPDATE public.codenexus_v2_direct_messages
             SET read_at = floor(extract(epoch FROM statement_timestamp()))::bigint
             WHERE sender_id = $1 AND recipient_id = $2 AND read_at IS NULL",
            &[&peer, &actor.id()],
        )?;
        Ok(())
    }
}
