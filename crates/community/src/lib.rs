//! Community & Collaboration domain crate (`codenexus-community`).
//!
//! Sole writer for the 9 Community-owned PostgreSQL tables:
//! `announcements`, `content_reports`, `direct_messages`, `notifications`,
//! `problem_discussions`, `study_groups`, `study_group_lists`,
//! `study_group_members`, and `user_follows`, plus consumer of
//! `codenexus_v2_notification_outbox`.

pub mod http;
pub mod migrations;
pub mod store;
pub mod sync;

use std::env;

use axum::http::HeaderValue;
use codenexus_core::runtime::{
    service::{serve_standalone, StandaloneServiceConfig},
    sync::{redis_url_from_env, spawn_domain_sync_thread},
    Result,
};
pub use store::{
    CollaborationError, CommunityError, CommunityStore, ContentReportRecord, DirectMessage,
    DirectMessagesResponse, DiscussionPost, FollowStatus, FollowedUserEntry, FollowingFeedItem,
    MessagePeerSummary, NotificationItem, NotificationsResponse, ScopedAnnouncement,
    StudyGroupDetail, StudyGroupList, StudyGroupMember, StudyGroupSummary, UserEventSnapshot,
};

pub const SERVICE_CONFIG: StandaloneServiceConfig = StandaloneServiceConfig {
    service_name: "community-service",
    env_prefix: "COMMUNITY",
    default_addr: "127.0.0.1:8086",
    token_header: "x-codenexus-community-token",
};

pub async fn serve(origin: HeaderValue) -> Result<()> {
    let _sync_guard = if let Some(redis_url) = redis_url_from_env()? {
        let db_url = env::var("CODENEXUS_COMMUNITY_DATABASE_URL")
            .or_else(|_| env::var("CODENEXUS_DATABASE_URL"))?;
        let consumer = format!("community-{}", std::process::id());
        Some(spawn_domain_sync_thread(
            "community",
            db_url,
            redis_url,
            move |client, bus, reclaim| {
                sync::community_sync_step(client, bus, &consumer, 128, reclaim)
            },
        )?)
    } else {
        None
    };
    serve_standalone::<CommunityStore, _>(SERVICE_CONFIG, origin, |pool, origin| {
        http::router(http::CommunityState { pool, origin })
    })
    .await
}
