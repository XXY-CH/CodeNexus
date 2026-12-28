//! Phase C (C1–C5): Unified notifications & direct messages, scoped class/grade
//! announcements, study groups, user follows & activity feed, and discussion moderation.

use std::collections::{BTreeMap, BTreeSet};

use postgres::GenericClient;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};

use super::{Result, Store};
use crate::identity::{Principal, Role};
use crate::progression::Difficulty;

const MAX_DM_BODY_CHARS: usize = 2000;
const MAX_DM_PER_MINUTE: i64 = 30;
const MAX_GROUP_NAME_CHARS: usize = 80;
const MAX_GROUP_DESC_CHARS: usize = 500;
const MAX_GROUP_LIST_TITLE_CHARS: usize = 120;
const MAX_GROUP_LIST_PROBLEMS: usize = 100;
const MAX_REPORT_REASON_CHARS: usize = 1000;
const MAX_MODERATION_NOTE_CHARS: usize = 1000;
const INVITE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug)]
pub enum CollaborationError {
    Forbidden,
    NotFound,
    InvalidInput(&'static str),
    RateLimited,
    Conflict(&'static str),
}

impl std::fmt::Display for CollaborationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Forbidden => f.write_str("forbidden"),
            Self::NotFound => f.write_str("not found"),
            Self::RateLimited => f.write_str("rate_limited"),
            Self::InvalidInput(code) | Self::Conflict(code) => f.write_str(code),
        }
    }
}

impl std::error::Error for CollaborationError {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NotificationItem {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub link_hash: String,
    pub read_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NotificationsResponse {
    pub unread_count: usize,
    pub notifications: Vec<NotificationItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DirectMessage {
    pub id: i64,
    pub sender_id: String,
    pub recipient_id: String,
    pub body: String,
    pub read_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MessagePeerSummary {
    pub peer_id: String,
    pub display_name: String,
    pub last_message: String,
    pub last_at: i64,
    pub unread_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DirectMessagesResponse {
    pub unread_messages: usize,
    pub peers: Vec<MessagePeerSummary>,
    pub messages: Vec<DirectMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScopedAnnouncement {
    pub id: i64,
    pub scope_kind: String,
    pub scope_id: String,
    pub title: String,
    pub body: String,
    pub severity: String,
    pub active: bool,
    pub created_by: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StudyGroupSummary {
    pub group_id: String,
    pub name: String,
    pub description: String,
    pub owner_id: String,
    pub invite_code: String,
    pub my_role: String,
    pub member_count: usize,
    pub list_count: usize,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StudyGroupMember {
    pub account_id: String,
    pub display_name: String,
    pub role: String,
    pub joined_at: i64,
    pub public_solved: usize,
    pub practice_score: u64,
    pub list_solved: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StudyGroupList {
    pub id: i64,
    pub group_id: String,
    pub title: String,
    pub problem_ids: Vec<String>,
    pub created_by: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StudyGroupDetail {
    pub group: StudyGroupSummary,
    pub members: Vec<StudyGroupMember>,
    pub lists: Vec<StudyGroupList>,
    pub total_list_problems: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FollowStatus {
    pub account_id: String,
    pub follower_count: usize,
    pub following_count: usize,
    pub is_following: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FollowedUserEntry {
    pub account_id: String,
    pub display_name: String,
    pub role: String,
    pub followed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FollowingFeedItem {
    pub kind: String,
    pub actor_id: String,
    pub actor_name: String,
    pub title: String,
    pub detail: String,
    pub link_hash: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserEventSnapshot {
    pub unread_notifications: i64,
    pub unread_messages: i64,
    pub latest_notification_id: i64,
    pub latest_dm_id: i64,
    pub latest_announcement_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_notification_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_dm_sender: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContentReportRecord {
    pub id: i64,
    pub target_kind: String,
    pub target_id: i64,
    pub reporter_id: String,
    pub reason: String,
    pub status: String,
    pub handled_by: Option<String>,
    pub action_taken: String,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
    pub target_problem_id: Option<String>,
    pub target_author_id: Option<String>,
    pub target_title: Option<String>,
    pub target_body: Option<String>,
}

fn valid_text(value: &str, max_chars: usize, allow_empty: bool) -> bool {
    if value.contains('\0') || value.chars().count() > max_chars {
        return false;
    }
    allow_empty || !value.trim().is_empty()
}

pub fn parse_grade_scope(scope_id: &str) -> Option<(String, i64, i16)> {
    let parts: Vec<&str> = scope_id.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let school_id = parts[0].trim();
    if school_id.is_empty() || school_id.len() > 128 || school_id.contains('\0') {
        return None;
    }
    let year: i64 = parts[1].parse().ok()?;
    let grade: i16 = parts[2].parse().ok()?;
    if !(2000..=2100).contains(&year) || !matches!(grade, 10..=12) {
        return None;
    }
    Some((school_id.to_owned(), year, grade))
}

pub fn generate_random_code(prefix: &str, len: usize) -> Result<String> {
    let mut bytes = vec![0u8; len];
    OsRng.try_fill_bytes(&mut bytes)?;
    let mut out = String::with_capacity(prefix.len() + len);
    out.push_str(prefix);
    for b in bytes {
        let idx = (b as usize) % INVITE_ALPHABET.len();
        out.push(INVITE_ALPHABET[idx] as char);
    }
    Ok(out)
}

/// Shared best-effort transactional helper to push a C1 notification from any store workflow.
pub(super) fn push_notification_tx(
    client: &mut impl GenericClient,
    recipient_id: &str,
    kind: &str,
    title: &str,
    body: &str,
    link_hash: &str,
) -> Result<()> {
    if recipient_id.trim().is_empty() || title.trim().is_empty() {
        return Ok(());
    }
    let truncated_title: String = title.trim().chars().take(160).collect();
    let truncated_body: String = body.trim().chars().take(500).collect();
    client.execute(
        "INSERT INTO public.codenexus_v2_notifications
             (recipient_id, kind, title, body, link_hash)
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &recipient_id,
            &kind,
            &truncated_title,
            &truncated_body,
            &link_hash,
        ],
    )?;
    Ok(())
}

impl Store {
    // ── C1: Unified Notifications ───────────────────────────────────────────

    pub fn list_notifications(
        &mut self,
        actor: &Principal,
        unread_only: bool,
        limit: i64,
    ) -> Result<NotificationsResponse> {
        let clamped = limit.clamp(1, 100);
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

    // ── C1: Direct Messages ─────────────────────────────────────────────────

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
             LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = a.peer_id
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
                "SELECT 1 FROM public.codenexus_v2_accounts WHERE id = $1 AND enabled = true",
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

    // ── C2: Scoped Class & Grade Announcements ──────────────────────────────

    pub fn list_scoped_announcements(
        &mut self,
        actor: &Principal,
        include_site: bool,
    ) -> Result<Vec<ScopedAnnouncement>> {
        let my_classes = self.my_classes(actor, None)?;
        let mut class_ids: BTreeSet<String> = BTreeSet::new();
        let mut grade_ids: BTreeSet<String> = BTreeSet::new();
        for c in &my_classes {
            class_ids.insert(c.class_id.clone());
            grade_ids.insert(format!("{}:{}:{}", c.school_id, c.academic_year, c.grade));
        }
        // School admins also see grade announcements for their administered schools.
        if actor.role() == Role::Teacher {
            let admin_grades = self.client.query(
                "SELECT r.school_id, r.academic_year, r.grade
                 FROM public.codenexus_v2_school_rosters r
                 JOIN public.codenexus_v2_school_admins a ON a.school_id = r.school_id
                 WHERE a.teacher_id = $1",
                &[&actor.id()],
            )?;
            for row in admin_grades {
                let sid: String = row.get(0);
                let yr: i64 = row.get(1);
                let gr: i16 = row.get(2);
                grade_ids.insert(format!("{sid}:{yr}:{gr}"));
            }
        }
        let class_vec: Vec<String> = class_ids.into_iter().collect();
        let grade_vec: Vec<String> = grade_ids.into_iter().collect();
        let rows = self.client.query(
            "SELECT id, scope_kind, scope_id, title, body, severity, active, created_by, created_at
             FROM public.codenexus_v2_announcements
             WHERE active = true
               AND (
                   ($1::boolean AND scope_kind = 'site')
                   OR (scope_kind = 'class' AND scope_id = ANY($2))
                   OR (scope_kind = 'grade' AND scope_id = ANY($3))
               )
             ORDER BY created_at DESC, id DESC
             LIMIT 50",
            &[&include_site, &class_vec, &grade_vec],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| ScopedAnnouncement {
                id: r.get(0),
                scope_kind: r.get(1),
                scope_id: r.get(2),
                title: r.get(3),
                body: r.get(4),
                severity: r.get(5),
                active: r.get(6),
                created_by: r.get(7),
                created_at: r.get(8),
            })
            .collect())
    }

    pub fn create_scoped_announcement(
        &mut self,
        actor: &Principal,
        scope_kind: &str,
        scope_id: &str,
        title: &str,
        body: &str,
        severity: &str,
    ) -> Result<ScopedAnnouncement> {
        if actor.role() != Role::Teacher {
            return Err(CollaborationError::Forbidden.into());
        }
        let title = title.trim();
        let body = body.trim();
        let scope_id = scope_id.trim();
        if !matches!(scope_kind, "site" | "grade" | "class")
            || !matches!(severity, "info" | "warning" | "maintenance")
            || !valid_text(title, 160, false)
            || !valid_text(body, 2000, false)
            || scope_id.contains('\0')
            || scope_id.len() > 256
        {
            return Err(CollaborationError::InvalidInput("invalid_announcement").into());
        }

        let mut recipients: BTreeSet<String> = BTreeSet::new();
        let normalized_scope_id: String = match scope_kind {
            "site" => {
                let is_op = self
                    .client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                        &[&actor.id()],
                    )?
                    .is_some();
                if !is_op {
                    return Err(CollaborationError::Forbidden.into());
                }
                String::new()
            }
            "class" => {
                let my_classes = self.my_classes(actor, None)?;
                let Some(cls) = my_classes.into_iter().find(|c| c.class_id == scope_id) else {
                    return Err(CollaborationError::Forbidden.into());
                };
                let mut tx = self.client.transaction()?;
                let roster = Self::roster_class(&mut tx, actor, &cls)?;
                tx.commit()?;
                for sid in roster.students {
                    recipients.insert(sid);
                }
                cls.class_id
            }
            "grade" => {
                let Some((school_id, year, grade)) = parse_grade_scope(scope_id) else {
                    return Err(CollaborationError::InvalidInput("invalid_grade_scope").into());
                };
                let is_admin = self
                    .client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_school_admins
                         WHERE school_id = $1 AND teacher_id = $2",
                        &[&school_id, &actor.id()],
                    )?
                    .is_some();
                if !is_admin {
                    return Err(CollaborationError::Forbidden.into());
                }
                let roster_row = self.client.query_opt(
                    "SELECT classes FROM public.codenexus_v2_school_rosters
                     WHERE school_id = $1 AND academic_year = $2 AND grade = $3",
                    &[&school_id, &year, &grade],
                )?;
                let Some(row) = roster_row else {
                    return Err(CollaborationError::NotFound.into());
                };
                let classes_val: serde_json::Value = row.get(0);
                if let Ok(rows) =
                    serde_json::from_value::<Vec<(String, Vec<String>, Vec<String>)>>(classes_val)
                {
                    for (_label, students, teachers) in rows {
                        for id in students.into_iter().chain(teachers) {
                            if id != actor.id() {
                                recipients.insert(id);
                            }
                        }
                    }
                }
                format!("{school_id}:{year}:{grade}")
            }
            _ => unreachable!(),
        };

        let mut tx = self.client.transaction()?;
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_announcements
                 (title, body, severity, active, created_by, created_at, scope_kind, scope_id)
             VALUES ($1, $2, $3, true, $4, floor(extract(epoch FROM statement_timestamp()))::bigint, $5, $6)
             RETURNING id, scope_kind, scope_id, title, body, severity, active, created_by, created_at",
            &[
                &title,
                &body,
                &severity,
                &actor.id(),
                &scope_kind,
                &normalized_scope_id,
            ],
        )?;
        let kind_label = if scope_kind == "grade" {
            "年级公告"
        } else {
            "班级公告"
        };
        let notif_title = format!("{kind_label}：{title}");
        let link = "#view=classroom";
        for uid in recipients {
            push_notification_tx(&mut tx, &uid, "announcement", &notif_title, body, link)?;
        }
        tx.commit()?;
        Ok(ScopedAnnouncement {
            id: row.get(0),
            scope_kind: row.get(1),
            scope_id: row.get(2),
            title: row.get(3),
            body: row.get(4),
            severity: row.get(5),
            active: row.get(6),
            created_by: row.get(7),
            created_at: row.get(8),
        })
    }

    pub fn deactivate_scoped_announcement(&mut self, actor: &Principal, id: i64) -> Result<bool> {
        if actor.role() != Role::Teacher || id <= 0 {
            return Err(CollaborationError::Forbidden.into());
        }
        let existing = self.client.query_opt(
            "SELECT scope_kind, scope_id, created_by
             FROM public.codenexus_v2_announcements
             WHERE id = $1 AND active = true",
            &[&id],
        )?;
        let Some(row) = existing else {
            return Ok(false);
        };
        let scope_kind: String = row.get(0);
        let scope_id: String = row.get(1);
        let created_by: String = row.get(2);

        let is_op = self
            .client
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                &[&actor.id()],
            )?
            .is_some();

        let allowed = if is_op {
            true
        } else if scope_kind == "class" {
            self.my_classes(actor, None)?
                .iter()
                .any(|c| c.class_id == scope_id)
        } else if scope_kind == "grade" {
            if let Some((school_id, _, _)) = parse_grade_scope(&scope_id) {
                self.client
                    .query_opt(
                        "SELECT 1 FROM public.codenexus_v2_school_admins
                         WHERE school_id = $1 AND teacher_id = $2",
                        &[&school_id, &actor.id()],
                    )?
                    .is_some()
            } else {
                false
            }
        } else {
            created_by == actor.id() && is_op
        };
        if !allowed {
            return Err(CollaborationError::Forbidden.into());
        }
        let updated = self.client.execute(
            "UPDATE public.codenexus_v2_announcements SET active = false WHERE id = $1 AND active = true",
            &[&id],
        )?;
        Ok(updated == 1)
    }

    // ── C3: Teams & Study Groups ────────────────────────────────────────────

    pub fn list_my_groups(&mut self, actor: &Principal) -> Result<Vec<StudyGroupSummary>> {
        let rows = self.client.query(
            "SELECT g.group_id, g.name, g.description, g.owner_id, g.invite_code, m.role, g.created_at,
                    (SELECT count(*) FROM public.codenexus_v2_study_group_members gm WHERE gm.group_id = g.group_id)::bigint AS member_count,
                    (SELECT count(*) FROM public.codenexus_v2_study_group_lists gl WHERE gl.group_id = g.group_id)::bigint AS list_count
             FROM public.codenexus_v2_study_groups g
             JOIN public.codenexus_v2_study_group_members m
               ON m.group_id = g.group_id AND m.account_id = $1
             ORDER BY g.created_at DESC, g.group_id ASC",
            &[&actor.id()],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| StudyGroupSummary {
                group_id: r.get(0),
                name: r.get(1),
                description: r.get(2),
                owner_id: r.get(3),
                invite_code: r.get(4),
                my_role: r.get(5),
                created_at: r.get(6),
                member_count: usize::try_from(r.get::<_, i64>(7).max(0)).unwrap_or(0),
                list_count: usize::try_from(r.get::<_, i64>(8).max(0)).unwrap_or(0),
            })
            .collect())
    }

    pub fn create_study_group(
        &mut self,
        actor: &Principal,
        name: &str,
        description: &str,
    ) -> Result<StudyGroupSummary> {
        let name = name.trim();
        let description = description.trim();
        if !valid_text(name, MAX_GROUP_NAME_CHARS, false)
            || !valid_text(description, MAX_GROUP_DESC_CHARS, true)
        {
            return Err(CollaborationError::InvalidInput("invalid_group").into());
        }
        let mut tx = self.client.transaction()?;
        super::lock_account_writes(&mut tx, actor.id())?;
        let owned_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_study_groups WHERE owner_id = $1",
                &[&actor.id()],
            )?
            .get(0);
        if owned_count >= 20 {
            return Err(CollaborationError::Conflict("group_limit_exceeded").into());
        }
        let group_id = generate_random_code("grp-", 10)?.to_ascii_lowercase();
        let invite_code = generate_random_code("GRP-", 8)?;
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_study_groups (group_id, name, description, owner_id, invite_code)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING created_at",
            &[&group_id, &name, &description, &actor.id(), &invite_code],
        )?;
        let created_at: i64 = row.get(0);
        tx.execute(
            "INSERT INTO public.codenexus_v2_study_group_members (group_id, account_id, role)
             VALUES ($1, $2, 'owner')",
            &[&group_id, &actor.id()],
        )?;
        tx.commit()?;
        Ok(StudyGroupSummary {
            group_id,
            name: name.to_owned(),
            description: description.to_owned(),
            owner_id: actor.id().to_owned(),
            invite_code,
            my_role: "owner".to_owned(),
            member_count: 1,
            list_count: 0,
            created_at,
        })
    }

    pub fn join_study_group(
        &mut self,
        actor: &Principal,
        invite_code: &str,
    ) -> Result<StudyGroupSummary> {
        let code = invite_code.trim().to_ascii_uppercase();
        if code.is_empty() || code.len() > 32 || code.contains('\0') {
            return Err(CollaborationError::InvalidInput("invalid_invite_code").into());
        }
        let mut tx = self.client.transaction()?;
        let row = tx.query_opt(
            "SELECT group_id, name, description, owner_id, invite_code, created_at
             FROM public.codenexus_v2_study_groups
             WHERE upper(invite_code) = $1 FOR UPDATE",
            &[&code],
        )?;
        let Some(g_row) = row else {
            return Err(CollaborationError::NotFound.into());
        };
        let group_id: String = g_row.get(0);
        let owner_id: String = g_row.get(3);
        let group_name: String = g_row.get(1);
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_study_group_members
             WHERE group_id = $1 AND account_id <> $2 OFFSET 199 LIMIT 1",
                &[&group_id, &actor.id()],
            )?
            .is_some()
        {
            return Err(CollaborationError::Conflict("group_full").into());
        }
        let inserted = tx.execute(
            "INSERT INTO public.codenexus_v2_study_group_members (group_id, account_id, role)
             VALUES ($1, $2, 'member')
             ON CONFLICT (group_id, account_id) DO NOTHING",
            &[&group_id, &actor.id()],
        )?;
        if inserted == 1 && owner_id != actor.id() {
            let title = format!("{} 加入了学习小组「{}」", actor.id(), group_name);
            let link = format!("#view=community&tab=groups&group={group_id}");
            push_notification_tx(&mut tx, &owner_id, "group_join", &title, "", &link)?;
        }
        let my_role: String = tx
            .query_one(
                "SELECT role FROM public.codenexus_v2_study_group_members
                 WHERE group_id = $1 AND account_id = $2",
                &[&group_id, &actor.id()],
            )?
            .get(0);
        let member_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_study_group_members WHERE group_id = $1",
                &[&group_id],
            )?
            .get(0);
        let list_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_study_group_lists WHERE group_id = $1",
                &[&group_id],
            )?
            .get(0);
        tx.commit()?;
        Ok(StudyGroupSummary {
            group_id,
            name: group_name,
            description: g_row.get(2),
            owner_id,
            invite_code: g_row.get(4),
            my_role,
            member_count: usize::try_from(member_count.max(0)).unwrap_or(0),
            list_count: usize::try_from(list_count.max(0)).unwrap_or(0),
            created_at: g_row.get(5),
        })
    }

    pub fn study_group_detail(
        &mut self,
        actor: &Principal,
        group_id: &str,
    ) -> Result<Option<StudyGroupDetail>> {
        if group_id.trim().is_empty() || group_id.len() > 64 || group_id.contains('\0') {
            return Ok(None);
        }
        let head = self.client.query_opt(
            "SELECT g.group_id, g.name, g.description, g.owner_id, g.invite_code, m.role, g.created_at
             FROM public.codenexus_v2_study_groups g
             JOIN public.codenexus_v2_study_group_members m
               ON m.group_id = g.group_id AND m.account_id = $2
             WHERE g.group_id = $1",
            &[&group_id, &actor.id()],
        )?;
        let Some(h) = head else {
            return Ok(None);
        };

        let list_rows = self.client.query(
            "SELECT id, group_id, title, problem_ids, created_by, created_at
             FROM public.codenexus_v2_study_group_lists
             WHERE group_id = $1
             ORDER BY created_at DESC, id DESC LIMIT 100",
            &[&group_id],
        )?;
        let mut all_list_problems: BTreeSet<String> = BTreeSet::new();
        let lists: Vec<StudyGroupList> = list_rows
            .into_iter()
            .map(|r| {
                let pids: Vec<String> = r.get(3);
                for p in &pids {
                    all_list_problems.insert(p.clone());
                }
                StudyGroupList {
                    id: r.get(0),
                    group_id: r.get(1),
                    title: r.get(2),
                    problem_ids: pids,
                    created_by: r.get(4),
                    created_at: r.get(5),
                }
            })
            .collect();

        let member_rows = self.client.query(
            "SELECT m.account_id,
                    COALESCE(NULLIF(rn.display_name, ''), m.account_id) AS display_name,
                    m.role, m.joined_at
             FROM public.codenexus_v2_study_group_members m
             LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = m.account_id
             WHERE m.group_id = $1
             ORDER BY m.joined_at ASC, m.account_id ASC LIMIT 200",
            &[&group_id],
        )?;
        let member_ids: Vec<String> = member_rows.iter().map(|r| r.get::<_, String>(0)).collect();

        // Compute public solves & shared-list checkins for every member in one query.
        let solve_rows = self.client.query(
            "SELECT DISTINCT e.owner, e.problem_id, c.difficulty
             FROM public.codenexus_v2_practice_evidence e
             JOIN public.codenexus_v2_visible_catalog c ON c.problem_id = e.problem_id
             WHERE e.owner = ANY($1) AND e.solved",
            &[&member_ids],
        )?;
        let mut stats: BTreeMap<String, (usize, u64, usize)> = BTreeMap::new();
        for sr in solve_rows {
            let owner: String = sr.get(0);
            let pid: String = sr.get(1);
            let diff: String = sr.get(2);
            let pts = Difficulty::from_key(&diff).map_or(0, Difficulty::practice_points);
            let entry = stats.entry(owner).or_insert((0, 0, 0));
            entry.0 += 1;
            entry.1 += pts;
            if all_list_problems.contains(&pid) {
                entry.2 += 1;
            }
        }

        let mut members: Vec<StudyGroupMember> = member_rows
            .into_iter()
            .map(|r| {
                let aid: String = r.get(0);
                let (public_solved, practice_score, list_solved) =
                    stats.get(&aid).copied().unwrap_or((0, 0, 0));
                StudyGroupMember {
                    account_id: aid,
                    display_name: r.get(1),
                    role: r.get(2),
                    joined_at: r.get(3),
                    public_solved,
                    practice_score,
                    list_solved,
                }
            })
            .collect();
        members.sort_by(|a, b| {
            b.list_solved
                .cmp(&a.list_solved)
                .then_with(|| b.practice_score.cmp(&a.practice_score))
                .then_with(|| b.public_solved.cmp(&a.public_solved))
                .then_with(|| a.account_id.cmp(&b.account_id))
        });

        let summary = StudyGroupSummary {
            group_id: h.get(0),
            name: h.get(1),
            description: h.get(2),
            owner_id: h.get(3),
            invite_code: h.get(4),
            my_role: h.get(5),
            member_count: members.len(),
            list_count: lists.len(),
            created_at: h.get(6),
        };
        Ok(Some(StudyGroupDetail {
            group: summary,
            members,
            lists,
            total_list_problems: all_list_problems.len(),
        }))
    }

    pub fn create_study_group_list(
        &mut self,
        actor: &Principal,
        group_id: &str,
        title: &str,
        problem_ids: &[String],
    ) -> Result<StudyGroupList> {
        let title = title.trim();
        if group_id.trim().is_empty()
            || !valid_text(title, MAX_GROUP_LIST_TITLE_CHARS, false)
            || problem_ids.is_empty()
            || problem_ids.len() > MAX_GROUP_LIST_PROBLEMS
        {
            return Err(CollaborationError::InvalidInput("invalid_group_list").into());
        }
        let mut deduped: Vec<String> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for raw in problem_ids {
            let p = raw.trim();
            if p.is_empty() || p.len() > 256 || p.contains('\0') {
                return Err(CollaborationError::InvalidInput("invalid_group_list").into());
            }
            if seen.insert(p.to_owned()) {
                deduped.push(p.to_owned());
            }
        }
        let mut tx = self.client.transaction()?;
        tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_study_groups WHERE group_id = $1 FOR UPDATE",
            &[&group_id],
        )?;
        let is_member = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_study_group_members
                 WHERE group_id = $1 AND account_id = $2",
                &[&group_id, &actor.id()],
            )?
            .is_some();
        if !is_member {
            return Err(CollaborationError::NotFound.into());
        }
        if tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_study_group_lists WHERE group_id = $1 OFFSET 99 LIMIT 1",
            &[&group_id],
        )?.is_some() {
            return Err(CollaborationError::Conflict("group_list_limit_exceeded").into());
        }
        let valid_rows = tx.query(
            "SELECT problem_id FROM public.codenexus_v2_visible_catalog
             WHERE problem_id = ANY($1)",
            &[&deduped],
        )?;
        let valid_set: BTreeSet<String> = valid_rows.into_iter().map(|r| r.get(0)).collect();
        if valid_set.len() != deduped.len() {
            return Err(CollaborationError::InvalidInput("invalid_group_list_problems").into());
        }
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_study_group_lists (group_id, title, problem_ids, created_by)
             VALUES ($1, $2, $3, $4)
             RETURNING id, created_at",
            &[&group_id, &title, &deduped, &actor.id()],
        )?;
        tx.commit()?;
        Ok(StudyGroupList {
            id: row.get(0),
            group_id: group_id.to_owned(),
            title: title.to_owned(),
            problem_ids: deduped,
            created_by: actor.id().to_owned(),
            created_at: row.get(1),
        })
    }

    pub fn delete_study_group_list(
        &mut self,
        actor: &Principal,
        group_id: &str,
        list_id: i64,
    ) -> Result<bool> {
        if list_id <= 0 {
            return Ok(false);
        }
        let mut tx = self.client.transaction()?;
        let role_row = tx.query_opt(
            "SELECT role FROM public.codenexus_v2_study_group_members
             WHERE group_id = $1 AND account_id = $2",
            &[&group_id, &actor.id()],
        )?;
        let Some(role_r) = role_row else {
            return Err(CollaborationError::NotFound.into());
        };
        let role: String = role_r.get(0);
        let deleted = tx.execute(
            "DELETE FROM public.codenexus_v2_study_group_lists
             WHERE id = $1 AND group_id = $2
               AND ($3 IN ('owner', 'admin') OR created_by = $4)",
            &[&list_id, &group_id, &role, &actor.id()],
        )?;
        tx.commit()?;
        Ok(deleted == 1)
    }

    pub fn leave_study_group(&mut self, actor: &Principal, group_id: &str) -> Result<bool> {
        let mut tx = self.client.transaction()?;
        tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_study_groups WHERE group_id = $1 FOR UPDATE",
            &[&group_id],
        )?;
        let role_row = tx.query_opt(
            "SELECT role FROM public.codenexus_v2_study_group_members
             WHERE group_id = $1 AND account_id = $2 FOR UPDATE",
            &[&group_id, &actor.id()],
        )?;
        let Some(r) = role_row else {
            return Ok(false);
        };
        let role: String = r.get(0);
        if role == "owner" {
            let member_count: i64 = tx
                .query_one(
                    "SELECT count(*) FROM public.codenexus_v2_study_group_members WHERE group_id = $1",
                    &[&group_id],
                )?
                .get(0);
            if member_count > 1 {
                return Err(
                    CollaborationError::Conflict("owner_cannot_leave_nonempty_group").into(),
                );
            }
            tx.execute(
                "DELETE FROM public.codenexus_v2_study_groups WHERE group_id = $1",
                &[&group_id],
            )?;
        } else {
            tx.execute(
                "DELETE FROM public.codenexus_v2_study_group_members
                 WHERE group_id = $1 AND account_id = $2",
                &[&group_id, &actor.id()],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    // ── C4: User Follows & Activity Feed ────────────────────────────────────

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
                "SELECT 1 FROM public.codenexus_v2_accounts WHERE id = $1 AND enabled = true",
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
                "SELECT 1 FROM public.codenexus_v2_accounts WHERE id = $1 AND enabled = true",
                &[&target],
            )?
            .is_some();
        if !exists {
            return Err(CollaborationError::NotFound.into());
        }
        super::lock_account_writes(&mut tx, actor.id())?;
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
             JOIN public.codenexus_v2_accounts a ON a.id = f.followee_id AND a.enabled = true
             LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = f.followee_id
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
        // Strictly aggregates ONLY public signals: public catalog AC submissions, visible
        // discussions/editorials (hidden_at IS NULL), and settled official contest ratings.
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
                 FROM public.codenexus_v2_submissions s
                 JOIN followed f ON f.followee_id = s.learner_id
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 JOIN public.codenexus_v2_visible_catalog c ON c.problem_id = s.problem_id
                 LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = s.learner_id
                 WHERE s.class_id IS NULL
                   AND s.contest_id IS NULL
                   AND t.result = '\"accepted\"'::jsonb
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
                 JOIN public.codenexus_v2_visible_catalog c ON c.problem_id = d.problem_id
                 LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = d.author_id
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
                 FROM public.codenexus_v2_contest_rating_history h
                 JOIN followed f ON f.followee_id = h.account_id
                 LEFT JOIN public.codenexus_v2_contests ct ON ct.contest_id = h.contest_id
                 LEFT JOIN public.codenexus_v2_practice_ranking_names rn ON rn.account_id = h.account_id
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

    // ── C5: Discussion Reports & Content Moderation ─────────────────────────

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
             JOIN public.codenexus_v2_visible_catalog c ON c.problem_id = d.problem_id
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
            // Resolve any sibling open reports on the same discussion atomically.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_rejects_invalid_grade_scopes() {
        assert_eq!(
            parse_grade_scope("north:2026:10"),
            Some(("north".to_owned(), 2026, 10))
        );
        assert_eq!(
            parse_grade_scope("east-high:2027:12"),
            Some(("east-high".to_owned(), 2027, 12))
        );
        assert_eq!(parse_grade_scope("north:2026:9"), None);
        assert_eq!(parse_grade_scope("north:2026"), None);
        assert_eq!(parse_grade_scope(":2026:10"), None);
    }

    #[test]
    fn generates_well_formed_group_invite_codes() {
        let code = generate_random_code("GRP-", 8).expect("code");
        assert!(code.starts_with("GRP-"));
        assert_eq!(code.len(), 12);
        assert!(code[4..].bytes().all(|b| INVITE_ALPHABET.contains(&b)));
    }
}
