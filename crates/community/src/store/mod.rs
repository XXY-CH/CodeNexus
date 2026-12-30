//! Community domain store (decomposed by responsibility).

mod announcements;
mod discussions;
mod groups;
mod messages;
mod moderation;
mod notifications;
mod social;

use postgres::{Client, GenericClient};
use serde::{Deserialize, Serialize};

use codenexus_core::{
    identity::Principal,
    runtime::{
        service::SessionStore,
        store::{
            connect_postgres, connect_postgres_for_reads, session_principal_for_client,
            session_still_active_for_client,
        },
        Result,
    },
};

pub use discussions::{CommunityError, DiscussionPost};

pub(crate) const MAX_DM_BODY_CHARS: usize = 2000;
pub(crate) const MAX_DM_PER_MINUTE: i64 = 30;
pub(crate) const MAX_GROUP_NAME_CHARS: usize = 80;
pub(crate) const MAX_GROUP_DESC_CHARS: usize = 500;
pub(crate) const MAX_GROUP_LIST_TITLE_CHARS: usize = 120;
pub(crate) const MAX_GROUP_LIST_PROBLEMS: usize = 100;
pub(crate) const MAX_REPORT_REASON_CHARS: usize = 1000;
pub(crate) const MAX_MODERATION_NOTE_CHARS: usize = 1000;

pub struct CommunityStore {
    pub(crate) client: Client,
}

impl CommunityStore {
    pub fn connect(url: &str) -> Result<Self> {
        Ok(Self {
            client: connect_postgres(url)?,
        })
    }

    pub fn connect_for_reads(url: &str) -> Result<Self> {
        Ok(Self {
            client: connect_postgres_for_reads(url)?,
        })
    }

    pub fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        session_principal_for_client(&mut self.client, token)
    }

    pub fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool> {
        session_still_active_for_client(&mut self.client, token, owner)
    }
}

impl SessionStore for CommunityStore {
    fn connect_for_reads(url: &str) -> Result<Self> {
        Self::connect_for_reads(url)
    }

    fn session_principal(&mut self, token: &str) -> Result<Option<Principal>> {
        Self::session_principal(self, token)
    }

    fn session_still_active(&mut self, token: &str, owner: &str) -> Result<bool> {
        Self::session_still_active(self, token, owner)
    }
}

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

pub(crate) fn valid_text(value: &str, max_chars: usize, allow_empty: bool) -> bool {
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

pub(crate) fn push_notification_tx(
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

pub(crate) fn drain_notification_outbox_tx(
    client: &mut impl GenericClient,
    recipient_id: &str,
) -> Result<()> {
    // In 4-DB cluster mode notifications arrive over Redis Streams (`codenexus:events:notifications`),
    // so `codenexus_v2_notification_outbox` does not exist in `codenexus_community` DB.
    let has_shared_outbox: bool = client
        .query_one(
            "SELECT to_regclass('public.codenexus_v2_notification_outbox') IS NOT NULL",
            &[],
        )?
        .get(0);
    if !has_shared_outbox {
        return Ok(());
    }
    client.execute(
        "WITH drained AS (
             DELETE FROM public.codenexus_v2_notification_outbox
             WHERE id IN (
                 SELECT id FROM public.codenexus_v2_notification_outbox
                 WHERE recipient_id = $1
                 ORDER BY id ASC
                 FOR UPDATE SKIP LOCKED
             )
             RETURNING recipient_id, kind, title, body, link_hash, created_at
         )
         INSERT INTO public.codenexus_v2_notifications
             (recipient_id, kind, title, body, link_hash, created_at)
         SELECT recipient_id, kind, title, body, link_hash, created_at
         FROM drained",
        &[&recipient_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use codenexus_core::runtime::store::generate_random_code;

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
    }
}
