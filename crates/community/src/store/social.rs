use codenexus_core::{
    identity::Principal,
    runtime::{store::lock_account_writes_tx, Result},
};

use super::{
    drain_notification_outbox_tx, push_notification_tx, CollaborationError, CommunityStore,
    FollowStatus, FollowedUserEntry, FollowingFeedItem, UserEventSnapshot,
};

impl CommunityStore {
    pub fn follow_status(
        &mut self,
        viewer: Option<&Principal>,
        target_id: &str,
    ) -> Result<Option<FollowStatus>> {
        let target = target_id.trim();
        if target.is_empty() || target.len() > 256 || target.contains('\0') {
            return Ok(None);
        }
        let exists = self
            .client
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_community_proj_accounts WHERE id = $1 AND enabled = true",
                &[&target],
            )?
            .is_some();
        if !exists {
            return Ok(None);
        }
        let follower_cnt: i64 = self
            .client
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_user_follows WHERE followee_id = $1",
                &[&target],
            )?
            .get(0);
        let following_cnt: i64 = self
            .client
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_user_follows WHERE follower_id = $1",
                &[&target],
            )?
            .get(0);
        let is_following = if let Some(v) = viewer {
            self.client
                .query_opt(
                    "SELECT 1 FROM public.codenexus_v2_user_follows
                     WHERE follower_id = $1 AND followee_id = $2",
                    &[&v.id(), &target],
                )?
                .is_some()
        } else {
            false
        };
        Ok(Some(FollowStatus {
            account_id: target.to_owned(),
            follower_count: usize::try_from(follower_cnt.max(0)).unwrap_or(0),
            following_count: usize::try_from(following_cnt.max(0)).unwrap_or(0),
            is_following,
        }))
    }

    pub fn follow_user(&mut self, actor: &Principal, target_id: &str) -> Result<FollowStatus> {
        let target = target_id.trim();
        if target.is_empty() || target.len() > 256 || target.contains('\0') || target == actor.id()
        {
            return Err(CollaborationError::InvalidInput("cannot_follow_target").into());
        }
        let mut tx = self.client.transaction()?;
        let exists = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_community_proj_accounts WHERE id = $1 AND enabled = true",
                &[&target],
            )?
            .is_some();
        if !exists {
            return Err(CollaborationError::NotFound.into());
        }
        lock_account_writes_tx(&mut tx, actor.id())?;
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_user_follows
             WHERE follower_id = $1 AND followee_id <> $2 OFFSET 199 LIMIT 1",
                &[&actor.id(), &target],
            )?
            .is_some()
        {
            return Err(CollaborationError::Conflict("follow_limit_exceeded").into());
        }
        let inserted = tx.execute(
            "INSERT INTO public.codenexus_v2_user_follows (follower_id, followee_id)
             VALUES ($1, $2)
             ON CONFLICT (follower_id, followee_id) DO NOTHING",
            &[&actor.id(), &target],
        )?;
        if inserted == 1 {
            let title = format!("{} 关注了你", actor.id());
            let link = format!("#view=user&id={}", actor.id());
            push_notification_tx(&mut tx, target, "follow", &title, "", &link)?;
        }
        tx.commit()?;
        self.follow_status(Some(actor), target)?
            .ok_or_else(|| CollaborationError::NotFound.into())
    }

    pub fn unfollow_user(&mut self, actor: &Principal, target_id: &str) -> Result<FollowStatus> {
        let target = target_id.trim();
        if target.is_empty() || target.len() > 256 || target.contains('\0') {
            return Err(CollaborationError::InvalidInput("cannot_follow_target").into());
        }
        self.client.execute(
            "DELETE FROM public.codenexus_v2_user_follows
             WHERE follower_id = $1 AND followee_id = $2",
            &[&actor.id(), &target],
        )?;
        self.follow_status(Some(actor), target)?
            .ok_or_else(|| CollaborationError::NotFound.into())
    }

    pub fn list_following(&mut self, actor: &Principal) -> Result<Vec<FollowedUserEntry>> {
        let rows = self.client.query(
            "SELECT f.followee_id,
                    COALESCE(NULLIF(rn.display_name, ''), f.followee_id) AS display_name,
                    a.role, f.created_at
             FROM public.codenexus_v2_user_follows f
             JOIN public.codenexus_v2_community_proj_accounts a ON a.id = f.followee_id AND a.enabled = true
             LEFT JOIN public.codenexus_v2_community_proj_ranking_names rn ON rn.account_id = f.followee_id
             WHERE f.follower_id = $1
             ORDER BY f.created_at DESC, f.followee_id ASC
             LIMIT 200",
            &[&actor.id()],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| FollowedUserEntry {
                account_id: r.get(0),
                display_name: r.get(1),
                role: r.get(2),
                followed_at: r.get(3),
            })
            .collect())
    }

    pub fn following_feed(
        &mut self,
        actor: &Principal,
        limit: i64,
    ) -> Result<Vec<FollowingFeedItem>> {
        let clamped = limit.clamp(1, 50);
        let rows = self.client.query(
            "WITH followed AS (
                 SELECT followee_id FROM public.codenexus_v2_user_follows WHERE follower_id = $1
             ),
             events AS (
                 (SELECT 'public_ac'::text AS kind,
                        s.learner_id AS actor_id,
                        COALESCE(NULLIF(rn.display_name, ''), s.learner_id) AS actor_name,
                        ('通过了公开题 ' || s.problem_id || ' · ' || c.title) AS title,
                        s.language AS detail,
                        ('#view=ide&problem=' || s.problem_id) AS link_hash,
                        s.received_at AS created_at
                 FROM public.codenexus_v2_community_proj_submissions s
                 JOIN followed f ON f.followee_id = s.learner_id
                 JOIN public.codenexus_v2_community_proj_visible_catalog c ON c.problem_id = s.problem_id
                 LEFT JOIN public.codenexus_v2_community_proj_ranking_names rn ON rn.account_id = s.learner_id
                 WHERE s.class_id IS NULL
                   AND s.contest_id IS NULL
                   AND s.result = '\"accepted\"'::jsonb
                 ORDER BY created_at DESC, actor_id ASC LIMIT $2)

                 UNION ALL

                 (SELECT CASE WHEN d.kind = 'editorial' THEN 'editorial' ELSE 'discussion' END AS kind,
                        d.author_id AS actor_id,
                        COALESCE(NULLIF(rn.display_name, ''), d.author_id) AS actor_name,
                        (CASE WHEN d.kind = 'editorial' THEN '发布了题解：' ELSE '发表了讨论：' END || d.title) AS title,
                        d.problem_id AS detail,
                        ('#view=ide&problem=' || d.problem_id) AS link_hash,
                        d.created_at AS created_at
                 FROM public.codenexus_v2_problem_discussions d
                 JOIN followed f ON f.followee_id = d.author_id
                 JOIN public.codenexus_v2_community_proj_visible_catalog c ON c.problem_id = d.problem_id
                 LEFT JOIN public.codenexus_v2_community_proj_ranking_names rn ON rn.account_id = d.author_id
                 WHERE d.hidden_at IS NULL
                 ORDER BY created_at DESC, actor_id ASC LIMIT $2)

                 UNION ALL

                 (SELECT 'contest_rating'::text AS kind,
                        h.account_id AS actor_id,
                        COALESCE(NULLIF(rn.display_name, ''), h.account_id) AS actor_name,
                        ('完成比赛 #' || h.rank::text || ' · ' || COALESCE(ct.title, h.contest_id)) AS title,
                        ('Rating ' || h.rating_before::text || ' → ' || h.rating_after::text) AS detail,
                        ('#view=contest-room&contest=' || h.contest_id) AS link_hash,
                        h.settled_at AS created_at
                 FROM public.codenexus_v2_community_proj_contest_rating_history h
                 JOIN followed f ON f.followee_id = h.account_id
                 LEFT JOIN public.codenexus_v2_community_proj_contests ct ON ct.contest_id = h.contest_id
                 LEFT JOIN public.codenexus_v2_community_proj_ranking_names rn ON rn.account_id = h.account_id
                 ORDER BY created_at DESC, actor_id ASC LIMIT $2)
             )
             SELECT kind, actor_id, actor_name, title, detail, link_hash, created_at
             FROM events
             ORDER BY created_at DESC, actor_id ASC
             LIMIT $2",
            &[&actor.id(), &clamped],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| FollowingFeedItem {
                kind: r.get(0),
                actor_id: r.get(1),
                actor_name: r.get(2),
                title: r.get(3),
                detail: r.get(4),
                link_hash: r.get(5),
                created_at: r.get(6),
            })
            .collect())
    }

    pub fn user_event_snapshot(&mut self, actor: &Principal) -> Result<UserEventSnapshot> {
        drain_notification_outbox_tx(&mut self.client, actor.id())?;
        let row = self.client.query_one(
            "SELECT
                 (SELECT count(*) FROM public.codenexus_v2_notifications
                  WHERE recipient_id = $1 AND read_at IS NULL)::bigint,
                 (SELECT count(*) FROM public.codenexus_v2_direct_messages
                  WHERE recipient_id = $1 AND read_at IS NULL)::bigint,
                 COALESCE((SELECT max(id) FROM public.codenexus_v2_notifications
                           WHERE recipient_id = $1), 0)::bigint,
                 COALESCE((SELECT max(id) FROM public.codenexus_v2_direct_messages
                           WHERE recipient_id = $1), 0)::bigint,
                 COALESCE((SELECT max(id) FROM public.codenexus_v2_announcements
                           WHERE active = true), 0)::bigint,
                 (SELECT title FROM public.codenexus_v2_notifications
                  WHERE recipient_id = $1 ORDER BY id DESC LIMIT 1),
                 (SELECT sender_id FROM public.codenexus_v2_direct_messages
                  WHERE recipient_id = $1 ORDER BY id DESC LIMIT 1)",
            &[&actor.id()],
        )?;
        Ok(UserEventSnapshot {
            unread_notifications: row.get(0),
            unread_messages: row.get(1),
            latest_notification_id: row.get(2),
            latest_dm_id: row.get(3),
            latest_announcement_id: row.get(4),
            latest_notification_title: row.get(5),
            latest_dm_sender: row.get(6),
        })
    }
}
